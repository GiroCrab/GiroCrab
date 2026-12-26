#!/usr/bin/env python3
"""One greeting for new issues; optional, validated Bank Community addition.

Reads the GitHub event as JSON, never evaluates user input or interpolates it
into shell commands. Uses only repository-scoped GITHUB_TOKEN via gh.
"""
import datetime as dt
import json
import os
from pathlib import Path
import subprocess
import sys

import bank_community as bc

MARKER = '<!-- girocrab-issue-welcome:v1 -->'
INVITE = '<!-- girocrab-bank-invite:v1 -->'
BOT = 'github-actions[bot]'
EXCLUDED_ASSOC = {'CONTRIBUTOR', 'COLLABORATOR', 'MEMBER', 'OWNER'}
VOLUNTEER_PREFIX = '[Bank Community]'


def gh(*args):
    return subprocess.check_output(['gh', *args], text=True, timeout=30)


def api(*args):
    return json.loads(gh('api', *args))


def pages(path):
    # Works with old and new gh versions: --paginate emits concatenated JSON arrays.
    text = gh('api', path, '--paginate')
    decoder, items = json.JSONDecoder(), []
    while text.strip():
        page, end = decoder.raw_decode(text.lstrip())
        if not isinstance(page, list):
            raise ValueError('expected an array of comments')
        items.extend(page)
        text = text.lstrip()[end:]
    return items


def bot_marker(comments, marker):
    return any(c.get('user', {}).get('login') == BOT and marker in (c.get('body') or '') for c in comments)


def previous_ai_invite(comments):
    # Preserve idempotency even if an old workflow run already commented.
    return bot_marker(comments, MARKER) or bot_marker(comments, 'Interaktive Mitbau-Anleitung öffnen')


def eligible_ai(issue, author, first_issue, no_pr):
    return (author.casefold() != 'dr-prinz' and issue.get('author_association') not in EXCLUDED_ASSOC
            and first_issue and no_pr)


def render_ai(author, number):
    template = (Path(__file__).with_name('issue_ai_invite.md')).read_text(encoding='utf-8')
    return template.replace('@@AUTHOR@@', '@' + author).replace('@@NUM@@', str(number)).strip()


def comment_payload(issue, original, community):
    if not original and not community:
        return ''
    return (original or 'Danke für deine Fehlermeldung! / Thanks for your issue! 🦀') + community + '\n\n' + MARKER


def main():
    event = json.loads(Path(os.environ['GITHUB_EVENT_PATH']).read_text())
    issue = event['issue']
    number, author = issue['number'], issue['user']['login']
    if (type(number) is not int or number < 1 or not bc.LOGIN.fullmatch(author)
            or issue['user'].get('type') == 'Bot' or issue.get('pull_request')):
        return
    if issue.get('title', '').startswith(VOLUNTEER_PREFIX):
        return  # A volunteer application is not a request to implement an issue.
    repo = os.environ['GH_REPO']
    comments = pages(f'repos/{repo}/issues/{number}/comments?per_page=100')
    if previous_ai_invite(comments):
        return
    original = ''
    if issue.get('author_association') not in EXCLUDED_ASSOC and author.casefold() != 'dr-prinz':
        previous = json.loads(gh('issue', 'list', '--author', author, '--state', 'all', '--limit', '2', '--json', 'number'))
        prs = json.loads(gh('pr', 'list', '--author', author, '--state', 'all', '--limit', '1', '--json', 'number'))
        if eligible_ai(issue, author, len(previous) <= 1, not prs):
            original = render_ai(author, number)
    community = ''
    # Disabled by default: a repository admin enables this after a test run.
    if os.environ.get('BANK_COMMUNITY_ENABLED') == 'true' and issue.get('title', '').startswith('[BUG]'):
        try:
            routes, data = bc.load()
            route = bc.explicit_route(issue.get('body'), routes)
            # Only a preconfigured label is used; no runtime creation of arbitrary labels.
            # Native Project auto-add can consume this label. Unverified reports stay in triage.
            if route is not None:
                try:
                    gh('issue', 'edit', str(number), '--add-label', 'bank-related')
                except subprocess.SubprocessError:
                    print('Project routing not configured; leaving issue in normal triage.', file=sys.stderr)
            if bc.invitation(data, route, author, bc.today()):
                # Avoid unsolicited repeat outreach. If the bounded search cannot
                # establish absence of other issues, suppress the invite.
                since = (bc.today() - dt.timedelta(days=30)).isoformat()
                prior = json.loads(gh('issue', 'list', '--author', author, '--state', 'all', '--limit', '100',
                                      '--search', f'created:>={since}', '--json', 'number,title,state'))
                pending = json.loads(gh('issue', 'list', '--author', author, '--state', 'open', '--limit', '100',
                                        '--search', '"[Bank Community]" in:title', '--json', 'title'))
                has_pending = len(pending) >= 100 or any(p['title'].startswith(VOLUNTEER_PREFIX) for p in pending)
                recent = len(prior) >= 100 or any(
                    bot_marker(pages(f'repos/{repo}/issues/{p["number"]}/comments?per_page=100'), INVITE)
                    for p in prior if p['number'] != number)
                community = bc.invitation(data, route, author, bc.today(), recent, has_pending)
        except (ValueError, KeyError, TypeError, OSError, subprocess.SubprocessError, SystemExit):
            # Never include the untrusted body, secrets or exception details in logs.
            print('Bank Community unavailable; preserving existing issue response.', file=sys.stderr)
    body = comment_payload(issue, original, community)
    if body:
        # Single comment; workflow concurrency prevents simultaneous writes.
        gh('issue', 'comment', str(number), '--body', body)


if __name__ == '__main__':
    main()
