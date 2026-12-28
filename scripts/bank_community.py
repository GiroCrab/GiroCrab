#!/usr/bin/env python3
"""Bank Community registry, coverage and safe matching (stdlib only).

The .yml registry deliberately uses the strict JSON subset of YAML 1.2 so CI
needs no extra parser or dependency. The connector catalogue is authoritative.
"""
import argparse
import datetime as dt
import html
import json
from pathlib import Path
import re
import sys

import sync_docs

ROOT = Path(__file__).resolve().parents[1]
REGISTRY = '.github/bank-community.yml'
MARKDOWN = 'docs/bank-coverage.md'
EXPORT = 'docs/bank-coverage.json'
LOGIN = re.compile(r'[A-Za-z0-9](?:[A-Za-z0-9-]{0,37}[A-Za-z0-9])?\Z')
PLATFORMS = {'macos', 'ios', 'linux', 'windows', 'android'}
JOIN_URL = 'https://github.com/GiroCrab/GiroCrab/issues/new?template=bank-volunteer.yml'


def require(condition, message):
    if not condition:
        raise ValueError(message)


def strict_object(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result, f'duplicate key: {key}')
        result[key] = value
    return result


def read_json(path):
    return json.loads(path.read_text(encoding='utf-8'), object_pairs_hook=strict_object)


def date(value):
    require(isinstance(value, str) and re.fullmatch(r'\d{4}-\d{2}-\d{2}', value), 'expected YYYY-MM-DD')
    return dt.date.fromisoformat(value)


def today():
    return dt.datetime.now(dt.timezone.utc).date()


def catalog(root=ROOT):
    """Use ConnectorKind::as_str keys; curated rows without a kind use their
    exact BANK_MATRIX name, while directory rows use the public routing keys.
    Only directory entries with registered testers are shown in coverage.
    """
    matrix, _ = sync_docs.read_facts(root)
    models = (root / 'girocrab-core/src/models.rs').read_text(encoding='utf-8')
    section = models.split('impl ConnectorKind {', 1)[1].split('pub fn from_str', 1)[0]
    keys = dict(re.findall(r'ConnectorKind::(\w+)\s*=>\s*"([^"]+)"', section))
    routes = {}

    def add(key, name, adapter, interface, curated, generic=False):
        require(key not in routes, f'duplicate catalogue route: {key}')
        routes[key] = dict(id=key, bank=name, adapter=adapter, interface=interface,
                           curated=curated, generic=generic, aliases=[])

    for row in matrix:
        kind, interface, name = row['kind'], row['interface'], row['name']
        key = keys[kind] if kind else 'matrix:' + name
        if interface == 'Fints':
            adapter = 'fints'
        elif interface == 'EnableBanking':
            adapter = 'enablebanking'
        else:
            adapter = key
        add(key, name, adapter, interface, True, key in {'fints', 'enablebanking'})
    named = {(r['bank'].casefold(), r['adapter']): r for r in routes.values() if not r['generic']}
    for filename, interface in [('fints_directory.tsv', 'Fints'), ('psd2_directory.tsv', 'EnableBanking')]:
        for line in (root / 'girocrab-core/data' / filename).read_text(encoding='utf-8').splitlines():
            if not line or line.startswith('#'):
                continue
            fields = line.split('\t')
            if interface == 'Fints':
                require(len(fields) == 3 and re.fullmatch(r'\d{8}', fields[0]), 'invalid FinTS directory row')
                key, name, adapter = 'fints:' + fields[0], fields[1], 'fints'
            else:
                require(len(fields) == 2 and re.fullmatch('[A-Z]{2}', fields[0]), 'invalid PSD2 directory row')
                key, name, adapter = f'enablebanking:{fields[0]}:{fields[1]}', fields[1] + f' ({fields[0]})', 'enablebanking'
            # The same access listed twice: the directory ID is an alias of the curated route.
            twin = named.get((name.casefold(), adapter))
            if twin:
                twin['aliases'].append(key)
            elif key not in routes:
                add(key, name, adapter, interface, False)
    return routes


def find_route(routes, key):
    return routes.get(key) or next((r for r in routes.values() if key in r['aliases']), None)


def load(root=ROOT):
    routes = catalog(root)
    data = read_json(root / REGISTRY)
    require(isinstance(data, dict) and set(data) == {'schema_version', 'coverage_as_of', 'targets', 'participants'}, 'invalid registry fields')
    require(data['schema_version'] == 1, 'unsupported schema')
    as_of = date(data['coverage_as_of'])
    require(as_of <= today(), 'coverage snapshot is in the future')
    targets = data['targets']
    require(isinstance(targets, dict) and set(targets) == {'maintainers', 'testers'}, 'invalid targets')
    require(all(type(v) is int and 1 <= v <= 20 for v in targets.values()), 'invalid target count')
    participants = data['participants']
    require(isinstance(participants, dict), 'participants must be an object')
    seen = set()
    adapters = {r['adapter'] for r in routes.values()}
    for login, person in participants.items():
        require(LOGIN.fullmatch(login) and '--' not in login and login.casefold() not in seen, 'invalid or duplicate GitHub login')
        seen.add(login.casefold())
        require(isinstance(person, dict) and set(person) == {'status', 'assignments'}, 'invalid participant fields')
        require(person['status'] in {'active', 'paused'}, 'invalid status')
        require(isinstance(person['assignments'], list) and person['assignments'], 'assignments required')
        unique = set()
        for assignment in person['assignments']:
            require(isinstance(assignment, dict), 'invalid assignment')
            role = assignment.get('role')
            if role == 'maintainer':
                require(set(assignment) == {'role', 'adapter', 'last_confirmed'}, 'invalid maintainer fields')
                key = assignment['adapter']
                require(isinstance(key, str) and key in adapters, 'unknown adapter')
            elif role == 'tester':
                require(set(assignment) == {'role', 'connection', 'platforms', 'last_confirmed'}, 'invalid tester fields')
                key = assignment['connection']
                route = find_route(routes, key) if isinstance(key, str) else None
                require(route and not route['generic'], 'unknown or generic test connection')
                key = assignment['connection'] = route['id']
                platforms = assignment['platforms']
                require(isinstance(platforms, list) and platforms and all(isinstance(p, str) and p in PLATFORMS for p in platforms), 'invalid platforms')
                require(len(platforms) == len(set(platforms)), 'duplicate platform')
            else:
                raise ValueError('invalid role')
            require((role, key) not in unique, 'duplicate role assignment')
            unique.add((role, key))
            require(date(assignment['last_confirmed']) <= as_of, 'confirmation after coverage snapshot')
    return routes, data


def participation_status(person, assignment, as_of):
    if person['status'] == 'paused':
        return 'paused'
    age = (as_of - date(assignment['last_confirmed'])).days
    return 'inactive' if age > 180 else 'unconfirmed' if age > 90 else 'active'


def active_members(data, route, as_of):
    maintainers, testers = set(), set()
    for login, person in data['participants'].items():
        for a in person['assignments']:
            if participation_status(person, a, as_of) != 'active':
                continue
            if a['role'] == 'maintainer' and a['adapter'] == route['adapter']:
                maintainers.add(login)
            if a['role'] == 'tester' and a['connection'] == route['id']:
                testers.add(login)
    return maintainers, testers


def coverage(routes, data):
    as_of = date(data['coverage_as_of'])
    registered = {a['connection'] for p in data['participants'].values() for a in p['assignments'] if a['role'] == 'tester'}
    rows = []
    for r in sorted(routes.values(), key=lambda r: (r['bank'].casefold(), r['id'])):
        if not (r['curated'] or r['id'] in registered):
            continue
        m, t = active_members(data, r, as_of)
        rows.append({**{k: r[k] for k in ('id', 'bank', 'adapter', 'interface', 'generic')},
                     'active_maintainers': len(m), 'active_testers': None if r['generic'] else len(t),
                     'maintainers_wanted': len(m) < data['targets']['maintainers'],
                     'testers_wanted': not r['generic'] and len(t) < data['targets']['testers']})
    return dict(schema_version=1, as_of=data['coverage_as_of'], targets=data['targets'], connections=rows)


def markdown(export):
    def cell(value):
        return str(value).replace('|', '\\|').replace('<', '&lt;')
    lines = ['# Bank Community Coverage / Bankpatenschaften', '',
             f"Stand / Snapshot: {export['as_of']}. Generated by `scripts/bank_community.py`.", '',
             'Betreuung ist **kein technischer Funktionsstatus**. / Coverage is not a technical verification status.', '',
             'Gemeinsame Adapter teilen sich ihre Maintainer. Tester werden pro Zugangsweg gezählt.', '',
             f'[Mitmachen / Volunteer]({JOIN_URL}) · [Programm / Program](bank-community.md)', '',
             '| Bank / Provider | Zugang / Access | Route ID | Maintainer | Tester | Gesucht / Wanted |',
             '| --- | --- | --- | ---: | ---: | --- |']
    for r in export['connections']:
        wanted = ', '.join(n for n, k in [('Maintainer', 'maintainers_wanted'), ('Tester', 'testers_wanted')] if r[k]) or '–'
        lines.append('| ' + ' | '.join(cell(v) for v in (r['bank'], sync_docs.INTERFACES['de'][r['interface']], '`' + r['id'] + '`', r['active_maintainers'], '–' if r['generic'] else r['active_testers'], wanted)) + ' |')
    return '\n'.join(lines) + '\n'


def render_site(export, page):
    esc = html.escape
    lines = ['<div class="matrix-wrap"><table class="bank-matrix"><thead><tr><th scope="col">Bank</th><th scope="col">Zugang</th><th scope="col">Entwickler</th><th scope="col">Tester</th><th scope="col">Gesucht</th></tr></thead><tbody>']
    for r in export['connections']:
        wanted = ', '.join(n for n, k in [('Entwickler', 'maintainers_wanted'), ('Tester', 'testers_wanted')] if r[k])
        if not wanted:
            continue
        values = (r['bank'], sync_docs.INTERFACES['de'][r['interface']], str(r['active_maintainers']), '–' if r['generic'] else str(r['active_testers']))
        lines.append('<tr>' + ''.join('<td>' + esc(v) + '</td>' for v in values) + '<td>' + esc(wanted) + '</td></tr>')
    lines += ['</tbody></table></div>', '<p class="matrix-note">Stand: ' + esc(export['as_of']) + '. Betreuung, nicht technischer Funktionsstatus. Entwickler gemeinsamer Adapter werden gemeinsam gezählt.</p>']
    markers = ('<!-- sync:bank-community:start -->', '<!-- sync:bank-community:end -->')
    require(all(page.count(m) == 1 for m in markers), 'community section must have exactly one marker pair')
    new, count = sync_docs.replace_block(page, lambda _: '\n' + '\n'.join(lines) + '\n', '<!-- sync:bank-community:start -->', '<!-- sync:bank-community:end -->')
    require(count == 1, 'community section must have exactly one marker pair')
    return new


INLINE_TOKEN = re.compile(r'`+|<!--')
BACKTICKS = re.compile(r'`+')


def strip_html_comments(line, in_comment, later_close=False):
    """Strip HTML comments, but leave same-line inline code spans literal."""
    visible = []
    pos = 0
    while pos < len(line):
        if in_comment:
            end = line.find('-->', pos)
            if end == -1:
                break
            pos, in_comment = end + 3, False
            continue
        token = INLINE_TOKEN.search(line, pos)
        if token is None:
            visible.append(line[pos:])
            break
        visible.append(line[pos:token.start()])
        if token[0] == '<!--':
            # An unmatched inline opener is literal Markdown. A root-level
            # comment block, however, can consume the rest of the document.
            # If a later close exists, conservatively keep hiding the span.
            if (''.join(visible).strip() and not later_close
                    and line.find('-->', token.end()) == -1):
                visible.append(token[0])
                pos = token.end()
                continue
            pos, in_comment = token.end(), True
            continue
        # An escaped opening backtick is literal, not a code delimiter.
        prefix = line[:token.start()]
        if (len(prefix) - len(prefix.rstrip('\\'))) % 2:
            pos = token.end()
            visible.append(token[0])
            continue
        # A code span closes only on a backtick run of the same length.
        # An unmatched run remains literal; it must not hide a real comment.
        closing = next((m for m in BACKTICKS.finditer(line, token.end())
                        if len(m[0]) == len(token[0])), None)
        pos = closing.end() if closing else token.end()
        visible.append(line[token.start():pos])
    return ''.join(visible), in_comment


def visible_root_lines(body):
    """Yield visible root-level lines; None marks a list/fence boundary.

    A deliberately narrow field reader, not a general Markdown renderer.
    """
    if not isinstance(body, str) or len(body) > 65536:
        return
    fence = None
    in_comment, list_indents = False, []
    lines = body.splitlines()
    last_close = max((i for i, line in enumerate(lines) if '-->' in line), default=-1)
    for i, line in enumerate(lines):
        # CommonMark expands tabs to four-column tab stops, including lists.
        line = line.expandtabs(4)
        # Only top-level fields count. Track list indentation so fenced code
        # inside a list is ignored without swallowing a following root field.
        indent = len(line) - len(line.lstrip(' '))
        if line.strip():
            while list_indents and indent < list_indents[-1]:
                if fence and fence[1] == list_indents[-1]:
                    fence = None  # The containing list ended.
                list_indents.pop()
        base = list_indents[-1] if list_indents else 0
        if fence:
            marker, offset = fence
            if re.fullmatch(r' {0,3}' + re.escape(marker[0]) + '{' + str(len(marker)) + r',}[ \t]*', line[offset:]):
                fence = None
            continue
        if not in_comment:
            # A list marker may introduce a nested fence on its own line.
            bullet = re.match(r'^ {0,3}(?:[-+*]|[0-9]{1,9}[.)]) +', line[base:])
            if bullet:
                base += bullet.end()
                list_indents.append(base)
                yield None
            if indent >= base + 4:
                continue  # Indented code, not a visible field or HTML comment.
            opener = re.match(r'^ {0,3}(`{3,}|~{3,})(.*)$', line[base:])
            if opener and (opener[1][0] == '~' or '`' not in opener[2]):
                fence = (opener[1], base)
                yield None
                continue
        if not in_comment and line.lstrip().startswith('>'):
            yield None
            continue
        line, in_comment = strip_html_comments(line, in_comment, later_close=i < last_close)
        if list_indents or len(line) - len(line.lstrip(' ')) >= 4:
            continue
        if line.lstrip().startswith('>'):
            yield None
            continue
        yield line.strip()


def explicit_route(body, routes):
    """Read only an explicit visible Bank / Konnektor field.

    Never infer a user's bank from their diagnostic connector inventory, logs,
    title or previous issues. Ambiguous names must be clarified by triage.
    """
    headings = {'bank / konnektor', 'bank / adapter', 'bank / connector'}
    values, field = [], False
    for line in visible_root_lines(body):
        if line is None:
            field = False
            continue
        if line.startswith('### '):
            field = line[4:].strip().casefold() in headings
            continue
        if field and line:
            values.append(line)
            field = False
    if len(values) != 1 or len(values[0]) > 200:
        return None
    value = values[0]
    # Explicit routing ID (e.g. fints:12030000), or exact catalogue name plus adapter.
    route = find_route(routes, value)
    if route and not route['generic'] and ':' in value:
        return route
    # PayPal has a dedicated connector and distinct PSD2 routes.
    # Require the exact case-sensitive dedicated ID, not a bare display name.
    if value.casefold() == 'paypal' and value != 'paypal':
        return None
    if ' | ' in value:
        bank, adapter = value.split(' | ', 1)
        matches = [r for r in routes.values() if not r['generic'] and r['bank'].casefold() == bank.casefold() and r['adapter'] == adapter]
    else:
        # Dedicated exact ID is only safe if not also a display/other-route name.
        matches = [r for r in routes.values() if not r['generic'] and (r['bank'].casefold() == value.casefold() or r['id'] == value)]
    return matches[0] if len(matches) == 1 else None


def invitation(data, route, author, as_of, recent=False, pending=False):
    if route is None or route['generic'] or recent or pending:
        return ''
    if author.casefold() in {u.casefold() for u in data['participants']}:
        return ''
    m, t = active_members(data, route, as_of)
    wanted = []
    if len(t) < data['targets']['testers']:
        wanted.append('Tester (ohne Programmierkenntnisse) / testers (no coding required)')
    if len(m) < data['targets']['maintainers']:
        wanted.append('Entwickler / maintainers')
    if not wanted:
        return ''
    return ('\n\n---\n\n**🦀 Bankpatenschaften / Bank Community**\n\n'
            'Für diesen Zugangsweg suchen wir: ' + '; '.join(wanted) + '.\n'
            'Mitmachen ist freiwillig; dein Fehlerbericht wird unabhängig davon bearbeitet. '
            'Keine Bankdaten oder Zugangsdaten veröffentlichen.\n\n'
            f'[Mitmachen / Volunteer]({JOIN_URL}) · '
            '[Informationen / Details](https://github.com/GiroCrab/GiroCrab/blob/main/docs/bank-community.md)\n\n'
            '<!-- girocrab-bank-invite:v1 -->')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('mode', choices=['generate', 'check', 'site', 'activity'])
    parser.add_argument('--root', type=Path, default=ROOT)
    parser.add_argument('--site', type=Path)
    args = parser.parse_args()
    routes, data = load(args.root)
    export = coverage(routes, data)
    if args.mode == 'activity':
        counts = {s: 0 for s in ('active', 'unconfirmed', 'inactive', 'paused')}
        for p in data['participants'].values():
            for a in p['assignments']:
                counts[participation_status(p, a, today())] += 1
        print(json.dumps(counts))
        return
    if args.mode == 'site':
        require(args.site is not None, '--site required')
        old = args.site.read_text(encoding='utf-8')
        new = render_site(export, old)
        if old != new:
            args.site.write_text(new, encoding='utf-8')
        return
    outputs = {MARKDOWN: markdown(export), EXPORT: json.dumps(export, ensure_ascii=False, indent=2) + '\n'}
    for name, contents in outputs.items():
        path = args.root / name
        if args.mode == 'check':
            require(path.exists() and path.read_text(encoding='utf-8') == contents, f'{name} stale; run generate')
        else:
            path.write_text(contents, encoding='utf-8')


if __name__ == '__main__':
    try:
        main()
    except (ValueError, KeyError, TypeError, OSError) as exc:
        sys.exit(f'bank community: {exc}')
