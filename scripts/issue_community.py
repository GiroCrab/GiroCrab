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
import time
from urllib.parse import urlencode

import bank_community as bc

MARKER = '<!-- girocrab-issue-welcome:v1 -->'
INVITE = '<!-- girocrab-bank-invite:v1 -->'
BOT = 'github-actions[bot]'
EXCLUDED_ASSOC = {'CONTRIBUTOR', 'COLLABORATOR', 'MEMBER', 'OWNER'}
VOLUNTEER_PREFIX = '[Bank Community]'
VOLUNTEER_LABEL = 'bank-community-application'
VOLUNTEER_FIELDS = {'### Rolle / Role', '### Freiwillige Teilnahme / Voluntary participation'}


class LabelHistoryUnavailable(RuntimeError):
    """Routing must be retried; outreach must remain suppressed."""


def volunteer_application(issue, *, allow_form=True):
    if issue.get('pull_request'):
        return False
    if (issue.get('title', '').startswith(VOLUNTEER_PREFIX)
            or any(label.get('name') == VOLUNTEER_LABEL for label in issue.get('labels', []))):
        return True
    # Retain detection if a title was edited or the form label was unavailable.
    # This is only an outreach exclusion, never a proof of consent or membership.
    return allow_form and VOLUNTEER_FIELDS <= set(bc.visible_root_lines(issue.get('body')))


def gh(*args, timeout=30):
    return subprocess.check_output(['gh', *args], text=True, timeout=timeout)


def api(*args, timeout=30):
    return json.loads(gh('api', *args, timeout=timeout))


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


def bounded_history_pages(path, budget):
    """Every REST page shares one request and time limit."""
    page = 1
    while True:
        remaining = budget['deadline'] - time.monotonic()
        if budget['requests'] <= 0 or remaining <= 0:
            raise TimeoutError('outreach history budget exhausted')
        budget['requests'] -= 1
        batch = api(path + ('&' if '?' in path else '?') + f'page={page}',
                    timeout=min(30, remaining))
        if not isinstance(batch, list) or len(batch) > 100:
            raise ValueError('invalid history page')
        yield from batch
        if len(batch) < 100:
            return
        page += 1


def outreach_history(repo, author, number, now):
    """Use REST (not the eventually consistent search index) and comment dates.

    A comment updates its issue, even when the issue was created months earlier.
    Search all recently updated issues by the original reporter, then inspect
    bot comments. API errors propagate so the caller can suppress outreach.
    """
    cutoff = now - dt.timedelta(days=30)
    query = urlencode({'creator': author, 'state': 'all', 'since': cutoff.strftime('%Y-%m-%dT%H:%M:%SZ'),
                       'per_page': 100})
    budget = {'requests': 20, 'deadline': time.monotonic() + 45}
    prior = bounded_history_pages(f'repos/{repo}/issues?{query}', budget)
    recent = False
    for issue in prior:
        if issue.get('pull_request') or issue['number'] == number:
            continue
        for comment in bounded_history_pages(f'repos/{repo}/issues/{issue["number"]}/comments?per_page=100', budget):
            if not bot_marker([comment], INVITE):
                continue
            created = dt.datetime.fromisoformat(comment['created_at'].replace('Z', '+00:00'))
            if created >= cutoff:
                recent = True
                break
        if recent:
            break
    query = urlencode({'creator': author, 'state': 'open', 'per_page': 100})
    pending = any(volunteer_application(issue)
                  for issue in bounded_history_pages(f'repos/{repo}/issues?{query}', budget))
    return recent, pending


def reconcile_route(repo, issue, route):
    """Retry missing labels, but respect a maintainer's explicit removal."""
    if route is None:
        return False
    if any(label['name'] == 'bank-related' for label in issue.get('labels', [])):
        return True
    try:
        events = pages(f'repos/{repo}/issues/{issue["number"]}/events?per_page=100')
    except (OSError, subprocess.SubprocessError, ValueError) as exc:
        # Without the label history, neither routing nor outreach is safe.
        raise LabelHistoryUnavailable('label history unavailable') from exc
    if any(event.get('event') == 'unlabeled' and (event.get('label') or {}).get('name') == 'bank-related'
           for event in events):
        return False
    gh('issue', 'edit', str(issue['number']), '--add-label', 'bank-related')
    return True


def main():
    event = json.loads(Path(os.environ['GITHUB_EVENT_PATH']).read_text())
    issue = event['issue']
    number, author = issue['number'], issue['user']['login']
    if (type(number) is not int or number < 1 or not bc.LOGIN.fullmatch(author)
            or issue['user'].get('type') == 'Bot' or issue.get('pull_request')):
        return
    repo = os.environ['GH_REPO']

    # Form-like text alone must never suppress the original bug-report welcome.
    def application(candidate):
        return volunteer_application(candidate, allow_form=not candidate.get('title', '').startswith('[BUG]'))

    if application(issue):
        # A rerun replays the opened event: the title may have been corrected since.
        issue = api(f'repos/{repo}/issues/{number}')
        if application(issue):
            return  # A volunteer application is not a request to implement an issue.
    comments = pages(f'repos/{repo}/issues/{number}/comments?per_page=100')
    already_welcomed = previous_ai_invite(comments)
    original = ''
    if not already_welcomed and issue.get('author_association') not in EXCLUDED_ASSOC and author.casefold() != 'dr-prinz':
        previous = json.loads(gh('issue', 'list', '--author', author, '--state', 'all', '--limit', '2', '--json', 'number'))
        prs = json.loads(gh('pr', 'list', '--author', author, '--state', 'all', '--limit', '1', '--json', 'number'))
        if eligible_ai(issue, author, len(previous) <= 1, not prs):
            original = render_ai(author, number)
    community = ''
    routing_failed = False
    # Disabled by default: a repository admin enables this after a test run.
    # Check the live title on reruns, not the immutable opened-event title.
    if os.environ.get('BANK_COMMUNITY_ENABLED') == 'true':
        try:
            routes, data = bc.load()
            # The opened event may be stale after user edits or a delayed rerun.
            try:
                current = api(f'repos/{repo}/issues/{number}')
                if (not isinstance(current, dict) or current.get('state') not in ('open', 'closed')
                        or not isinstance(current.get('title'), str)):
                    raise ValueError('invalid issue response')
            except (ValueError, OSError, subprocess.SubprocessError):
                routing_failed = True
                current = {}
                print('Current issue unavailable; rerun to retry routing.', file=sys.stderr)
            route = (bc.explicit_route(current.get('body'), routes)
                     if current.get('state') == 'open' and current['title'].startswith('[BUG]')
                     and not volunteer_application(current, allow_form=False) else None)
            try:
                if not reconcile_route(repo, current, route):
                    route = None
            except LabelHistoryUnavailable:
                routing_failed = True
                route = None
                print('Label history unavailable; rerun to retry routing.', file=sys.stderr)
            except (OSError, subprocess.SubprocessError):
                routing_failed = True
                print('Project routing failed; rerun to retry the label.', file=sys.stderr)
            if not already_welcomed and bc.invitation(data, route, author, bc.today()):
                recent, has_pending = outreach_history(repo, author, number, dt.datetime.now(dt.timezone.utc))
                community = bc.invitation(data, route, author, bc.today(), recent, has_pending)
        except (ValueError, KeyError, TypeError, OSError, subprocess.SubprocessError, SystemExit):
            # Never include the untrusted body, secrets or exception details in logs.
            print('Bank Community unavailable; preserving existing issue response.', file=sys.stderr)
    body = comment_payload(issue, original, community)
    if body and not already_welcomed:
        # Author-scoped queue serializes the history check and comment write.
        gh('issue', 'comment', str(number), '--body', body)
    if routing_failed:
        # Make recovery visible in Actions without duplicating a welcome.
        sys.exit('Bank Community routing incomplete; rerun after fixing label access.')


if __name__ == '__main__':
    main()
