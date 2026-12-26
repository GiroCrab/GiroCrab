#!/usr/bin/env python3
"""Propose aggregated coverage changes as a website draft PR, never merge."""
import argparse
import base64
import hashlib
import json
import os
import re
import subprocess
import sys

import bank_community as bc

SITE = 'repos/GiroCrab/girocrab.de'
SOURCE = 'repos/GiroCrab/GiroCrab'
FILE = 'bankpatenschaft.html'
PREFIX = 'automation/bank-community-coverage-'
SHA = re.compile(r'[0-9a-f]{40}\Z')


def api(path, payload=None):
    cmd = ['gh', 'api', path]
    if payload is not None:
        cmd += ['--method', 'POST', '--input', '-']
    env = os.environ.copy()
    if path.startswith(SOURCE + '/'):
        env['GH_TOKEN'] = env.get('BANK_COMMUNITY_SOURCE_TOKEN', env.get('GH_TOKEN', ''))
    return json.loads(subprocess.check_output(
        cmd, env=env, input=json.dumps(payload) if payload is not None else None,
        text=True, timeout=30))


def head(repo):
    value = api(f'{repo}/git/ref/heads/main')['object']['sha']
    bc.require(SHA.fullmatch(value), 'invalid main ref')
    return value


def sync(source, apply=False):
    bc.require(SHA.fullmatch(source), 'invalid source commit')
    bc.require(not apply or os.environ.get('BANK_COMMUNITY_SITE_SYNC_ENABLED') == 'true',
               'website writes disabled')
    bc.require(head(SOURCE) == source, 'source is no longer current main')
    base = head(SITE)
    document = api(f'{SITE}/contents/{FILE}?ref={base}')
    bc.require(document['type'] == 'file' and document['encoding'] == 'base64', 'unexpected website file')
    old = base64.b64decode(document['content']).decode('utf-8')
    routes, data = bc.load()
    new = bc.render_site(bc.coverage(routes, data), old)
    if new == old:
        return 'Coverage already current; no PR needed.'
    if not apply:
        return 'Coverage differs; dry-run, no writes.'
    # One open coverage PR at a time; don't supersede human-reviewed changes.
    prs = api(f'{SITE}/pulls?state=open&base=main&per_page=100')
    bc.require(isinstance(prs, list) and len(prs) < 100, 'too many open PRs; review manually')
    if any((pr['head'].get('repo') or {}).get('full_name', '').casefold() == 'girocrab/girocrab.de'
           and pr['head']['ref'].startswith(PREFIX) for pr in prs):
        return 'Existing coverage PR awaits review; no changes made.'
    digest = hashlib.sha256(new.encode('utf-8')).hexdigest()[:16]
    branch = PREFIX + base[:12] + '-' + digest
    refs = api(f'{SITE}/git/matching-refs/heads/{branch}')
    bc.require(not refs, 'coverage branch already exists; inspect and recover manually')
    bc.require(head(SITE) == base and head(SOURCE) == source, 'main advanced; retry later')
    commit = api(f'{SITE}/git/commits/{base}')
    tree = api(f'{SITE}/git/trees', {'base_tree': commit['tree']['sha'], 'tree': [
        {'path': FILE, 'mode': '100644', 'type': 'blob', 'content': new}]})
    message = ('docs: Bankenpatenschaft-Abdeckung aktualisieren\n\n'
               f'Quelle: GiroCrab/GiroCrab@{source}')
    proposal = api(f'{SITE}/git/commits', {'message': message, 'tree': tree['sha'], 'parents': [base]})
    bc.require(head(SITE) == base and head(SOURCE) == source, 'main advanced; retry later')
    # Only create a new ref; never update or overwrite an existing one.
    api(f'{SITE}/git/refs', {'ref': 'refs/heads/' + branch, 'sha': proposal['sha']})
    api(f'{SITE}/pulls', {'title': 'docs: Bankenpatenschaft-Abdeckung aktualisieren',
        'body': f'Automatisch generierte, aggregierte Abdeckung aus GiroCrab/GiroCrab@{source}.\n\n'
                'Bitte Tabelle, Datenschutz und korrekte Darstellung prüfen. '
                'Nur der markierte Tabellenbereich von bankpatenschaft.html wurde aktualisiert. '
                'Keine automatische Veröffentlichung oder Zusammenführung.',
        'head': branch, 'base': 'main', 'draft': True})
    return 'Website draft PR created; manual review required.'


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--apply', action='store_true')
    args = parser.parse_args()
    source = subprocess.check_output(['git', 'rev-parse', 'HEAD'], text=True, timeout=10).strip()
    try:
        print(sync(source, args.apply))
    except (ValueError, KeyError, TypeError, OSError, subprocess.SubprocessError, SystemExit):
        sys.exit('Website sync blocked; check configuration, current main and existing coverage branches.')


if __name__ == '__main__':
    main()
