#!/usr/bin/env python3
"""Opt-in test requests and self-confirmations; no live writes by default."""
import argparse
import copy
import datetime as dt
import json
import os
from pathlib import Path
import re
import subprocess
import sys
from urllib.parse import quote

import bank_community as bc
import issue_community as ic
import bank_project as bp

ACTIVITY_TITLE = '[Bank Community] Activity / Aktivität'
REMINDER = '<!-- girocrab-bank-activity:v1 -->'
TEST_MARKER = '<!-- girocrab-bank-test:v1:'
RELEASE_TAG = re.compile(r'[A-Za-z0-9][A-Za-z0-9._-]{0,99}\Z')


def timestamp(comment):
    return dt.datetime.fromisoformat(comment['created_at'].replace('Z', '+00:00'))


def bot_comments(comments, marker):
    return [c for c in comments if ic.bot_marker([c], marker)]


def test_request(issue, routes, registry, release, comments, now):
    desired = bp.plan(issue, routes, registry)
    if not desired or not desired['testers']:
        return '', 0
    release_id, tag = release['id'], release['tag_name']
    bc.require(type(release_id) is int and release_id > 0 and RELEASE_TAG.fullmatch(tag)
               and release['draft'] is False and release.get('published_at')
               and any(a.get('state') == 'uploaded' for a in release.get('assets', [])),
               'Not a published project release with an uploaded asset')
    marker = f'{TEST_MARKER}{release_id} -->'
    prior = bot_comments(comments, TEST_MARKER)
    if ic.bot_marker(prior, marker) or any(timestamp(c) >= now - dt.timedelta(days=7) for c in prior):
        return '', 0
    # Limit mentions, preferring testers not already asked in this issue.
    previously_asked = {login.casefold() for c in prior for login in re.findall(r'@([A-Za-z0-9-]+)', c['body'])}
    testers = sorted(desired['testers'], key=lambda u: (u.casefold() in previously_asked, u.casefold()))[:5]
    mentions = ' '.join('@' + u for u in testers)
    url = 'https://github.com/GiroCrab/GiroCrab/releases/tag/' + quote(tag, safe='')
    body = (f'**Bank Community – Testanfrage / Test request**\n\n{mentions}\n\n'
            f'Bitte prüft, falls möglich, die hier beschriebene Korrektur mit dem '
            f'[offiziellen GiroCrab-Release]({url}). / Please verify this fix with the official release.\n\n'
            'Freiwillig; keine echten Zahlungen ausführen. Bitte nur Erfolg/Fehler und Plattform melden, '
            'keine Zugangsdaten, Kontodaten oder unbereinigten Logs.\n\n' + marker)
    return body, len(testers)


def check_route(issue, routes, route_id):
    expected = bc.find_route(routes, route_id) if route_id else None
    bc.require(expected and bc.explicit_route(issue.get('body'), routes) == expected,
               'issue route differs from the verified route')


def confirmations(registry, comments, as_of):
    """Only original, unedited self-confirmation commands count, never proxy replies."""
    known = {u.casefold(): u for u in registry['participants']}
    dates = {}
    for c in comments:
        user = c.get('user') or {}
        login = known.get(user.get('login', '').casefold())
        if (not login or user.get('type') != 'User' or c.get('body', '').strip() != '/bank-confirm'
                or c.get('updated_at') != c.get('created_at')):
            continue
        if registry['participants'][login]['status'] != 'active':
            continue
        day = timestamp(c).astimezone(dt.timezone.utc).date()
        if day <= as_of:
            dates[login] = max(day, dates.get(login, day))
    proposal = copy.deepcopy(registry)
    changed = 0
    for login, day in dates.items():
        for assignment in proposal['participants'][login]['assignments']:
            if day > bc.date(assignment['last_confirmed']):
                assignment['last_confirmed'] = day.isoformat()
                changed += 1
    if changed:
        proposal['coverage_as_of'] = as_of.isoformat()
    return proposal, changed


def activity_reminder(registry, comments, now):
    # Recent self-confirmations already count for reminders, even before review
    # of the proposed registry update. Never contact paused/inactive members.
    effective, _ = confirmations(registry, comments, now.date())
    recently_asked = {login.casefold() for c in bot_comments(comments, REMINDER)
                      if timestamp(c) >= now - dt.timedelta(days=30)
                      for login in re.findall(r'@([A-Za-z0-9-]+)', c['body'])}
    recipients = sorted(u for u, p in effective['participants'].items()
                        if u.casefold() not in recently_asked and any(
                            bc.participation_status(p, a, now.date()) == 'unconfirmed'
                            for a in p['assignments']))[:20]
    if not recipients:
        return '', 0
    return ('**Bank Community – Aktivitätsbestätigung / Activity check**\n\n'
            + ' '.join('@' + u for u in recipients)
            + '\n\nWenn du alle aktuell eingetragenen Patenschaften weiterführen möchtest, '
            'antworte bitte ausschließlich mit `/bank-confirm`. / To confirm all current assignments, '
            'reply with `/bank-confirm`. Bei Änderungen, Pause oder Ausstieg kontaktiere die Maintainer. '
            'Keine Bank- oder Kontodaten veröffentlichen.\n\n' + REMINDER), len(recipients)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('mode', choices=['test', 'remind', 'confirmations'])
    parser.add_argument('--issue-number', type=int)
    parser.add_argument('--release-tag')
    parser.add_argument('--route-id', help='route the fix was verified for (test only)')
    parser.add_argument('--apply', action='store_true')
    parser.add_argument('--proposal', type=Path, help='local reviewed registry proposal; confirmations only')
    args = parser.parse_args()
    repo = os.environ.get('GH_REPO')
    bc.require(repo == 'GiroCrab/GiroCrab', 'unexpected repository')
    bc.require(not args.apply or os.environ.get('BANK_COMMUNITY_NOTIFY_ENABLED') == 'true', 'notifications disabled')
    bc.require(not args.proposal or args.mode == 'confirmations' and not args.apply, 'invalid proposal mode')
    bc.require(not args.apply or args.mode != 'confirmations', 'confirmations never write GitHub')
    number = args.issue_number if args.mode == 'test' else int(os.environ['BANK_COMMUNITY_ACTIVITY_ISSUE'])
    bc.require(type(number) is int and number > 0, 'invalid issue number')
    issue = ic.api(f'repos/{repo}/issues/{number}')
    bc.require(issue.get('state') == 'open' and not issue.get('pull_request'), 'not an open issue')
    if args.mode != 'test':
        bc.require(issue.get('title') == ACTIVITY_TITLE, 'activity coordination issue title mismatch')
    comments = ic.pages(f'repos/{repo}/issues/{number}/comments?per_page=100')
    routes, registry = bc.load()
    now = dt.datetime.now(dt.timezone.utc)
    if args.mode == 'confirmations':
        proposal, changed = confirmations(registry, comments, now.date())
        if args.proposal:
            # Exclusive create, never overwrite a local registry or another proposal.
            with args.proposal.open('x', encoding='utf-8') as f:
                json.dump(proposal, f, ensure_ascii=False, indent=2)
                f.write('\n')
        print(f'{changed} assignment confirmations; review registry proposal before publishing.')
        return
    if args.mode == 'test':
        bc.require(args.release_tag and RELEASE_TAG.fullmatch(args.release_tag), 'invalid release tag')
        release = ic.api(f'repos/{repo}/releases/tags/{quote(args.release_tag, safe="")}')
        bc.require(release.get('tag_name') == args.release_tag, 'release tag mismatch')
        # Never ask testers of another route because the issue was edited after the check.
        check_route(issue, routes, args.route_id)
        body, count = test_request(issue, routes, registry, release, comments, now)
    else:
        body, count = activity_reminder(registry, comments, now)
    if args.apply and body:
        ic.gh('issue', 'comment', str(number), '--body', body)
    print(f'{args.mode}: {count} recipients; {"live" if args.apply else "dry-run"}. No names in summary.')


if __name__ == '__main__':
    try:
        main()
    except (ValueError, KeyError, TypeError, OSError, subprocess.SubprocessError):
        sys.exit('Bank Community notification/confirmation failed; check configuration and retry.')
