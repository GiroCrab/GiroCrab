#!/usr/bin/env python3
"""Bank Community Project routing. Dry-run by default; no unsolicited comments."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys

import bank_community as bc
import issue_community as ic

FIELDS = {'Bank': 'bank', 'Route ID': 'id', 'Connector': 'adapter'}


def plan(issue, routes, registry):
    if (issue.get('state') != 'open' or issue.get('pull_request')
            or issue.get('user', {}).get('type') == 'Bot'
            or not issue.get('title', '').startswith('[BUG]')):
        return None
    route = bc.explicit_route(issue.get('body'), routes)
    if route is None:
        return None
    maintainers, testers = bc.active_members(registry, route, bc.today())
    return {'fields': {name: route[key] for name, key in FIELDS.items()},
            'maintainers': sorted(maintainers, key=str.casefold),
            'testers': sorted(testers, key=str.casefold)}


def graphql(query, variables):
    # The installation token is separate from the repository token used by gh.
    env = {**os.environ, 'GH_TOKEN': os.environ['BANK_PROJECT_TOKEN']}
    result = subprocess.run(['gh', 'api', 'graphql', '--input', '-'],
                            input=json.dumps({'query': query, 'variables': variables}),
                            text=True, capture_output=True, timeout=30, env=env)
    if result.returncode:
        raise ValueError('Project API request failed')
    response = json.loads(result.stdout)
    bc.require(not response.get('errors') and isinstance(response.get('data'), dict), 'Project API returned errors')
    return response['data']


def project_config(number):
    data = graphql('''query($number:Int!) {
      organization(login:"GiroCrab") { projectV2(number:$number) {
        id fields(first:100) { pageInfo { hasNextPage } nodes {
          ... on ProjectV2Field { id name dataType }
        } }
      } }
    }''', {'number': number})
    project = data['organization']['projectV2']
    bc.require(project and not project['fields']['pageInfo']['hasNextPage'], 'Project not found or too many fields')
    fields = {}
    for field in project['fields']['nodes']:
        if field and field.get('name') in FIELDS:
            bc.require(field['dataType'] == 'TEXT' and field['name'] not in fields, 'Expected unique text fields')
            fields[field['name']] = field['id']
    bc.require(set(fields) == set(FIELDS), 'Project routing fields missing')
    return project['id'], fields


def item_values(item_id):
    data = graphql('''query($id:ID!) {
      node(id:$id) { ... on ProjectV2Item {
        isArchived
        bank:fieldValueByName(name:"Bank") { ... on ProjectV2ItemFieldTextValue { text } }
        route:fieldValueByName(name:"Route ID") { ... on ProjectV2ItemFieldTextValue { text } }
        connector:fieldValueByName(name:"Connector") { ... on ProjectV2ItemFieldTextValue { text } }
      } }
    }''', {'id': item_id})['node']
    bc.require(data is not None, 'Project item not found')
    return data['isArchived'], {name: (data[key] or {}).get('text') for name, key in
                                [('Bank', 'bank'), ('Route ID', 'route'), ('Connector', 'connector')]}


def reconcile_fields(project_id, field_ids, item_id, desired):
    archived, current = item_values(item_id)
    if archived or any(current[k] and current[k] != v for k, v in desired.items()):
        return False  # Never overwrite manually triaged routes or revive archives.
    for name, value in desired.items():
        if not current[name]:
            graphql('''mutation($project:ID!,$item:ID!,$field:ID!,$value:String!) {
              updateProjectV2ItemFieldValue(input:{projectId:$project,itemId:$item,
                fieldId:$field,value:{text:$value}}) { projectV2Item { id } }
            }''', {'project': project_id, 'item': item_id, 'field': field_ids[name], 'value': value})
    return True


def sync(issue, desired, project_number, repo):
    # The reporter may have edited the issue since it was read: do not copy a stale route.
    current = ic.api(f'repos/{repo}/issues/{issue["number"]}')
    if any(current.get(k) != issue.get(k) for k in ('state', 'title', 'body')):
        return 'issue changed meanwhile; rerun to route it'
    project_id, fields = project_config(project_number)
    # GitHub returns the existing item ID if this issue is already in the Project.
    item = graphql('''mutation($project:ID!,$issue:ID!) {
      addProjectV2ItemById(input:{projectId:$project,contentId:$issue}) { item { id } }
    }''', {'project': project_id, 'issue': issue['node_id']})['addProjectV2ItemById']['item']['id']
    if not reconcile_fields(project_id, fields, item, desired['fields']):
        return 'existing route differs or is archived; manual triage required'
    # Assignment is opt-in in the registry, does not grant rights, and respects
    # existing assignees. Use the repository token, not Project App privileges.
    latest = ic.api(f'repos/{repo}/issues/{issue["number"]}')
    if latest.get('state') != 'open' or latest.get('assignees') or latest.get('body') != issue.get('body'):
        return 'project routed; existing assignment preserved'
    if desired['maintainers']:
        assignable = {u['login'].casefold() for u in ic.pages(f'repos/{repo}/assignees?per_page=100')}
        candidate = next((u for u in desired['maintainers'] if u.casefold() in assignable), None)
        if candidate:
            # Additive endpoint: never rewrites the list of assignees.
            ic.gh('api', f'repos/{repo}/issues/{issue["number"]}/assignees', '-f', f'assignees[]={candidate}')
            return 'project routed; maintainer assigned'
    return 'project routed; manual assignment needed'


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument('--issue-file', type=Path, help='synthetic local dry-run fixture')
    source.add_argument('--issue-number', type=int)
    parser.add_argument('--apply', action='store_true')
    args = parser.parse_args()
    repo = os.environ.get('GH_REPO', '')
    if args.issue_file:
        bc.require(not args.apply, 'local fixtures are dry-run only')
        issue = json.loads(args.issue_file.read_text())
    else:
        bc.require(repo == 'GiroCrab/GiroCrab' and args.issue_number > 0, 'invalid repository or issue number')
        issue = ic.api(f'repos/{repo}/issues/{args.issue_number}')
    routes, registry = bc.load()
    desired = plan(issue, routes, registry)
    if desired is None:
        print('No unambiguous open bank issue; no changes.')
        return
    if not args.apply:
        # Project fields are public catalogue identifiers; never log participant
        # names or the reporter's issue body. No API writes or App token needed.
        print(json.dumps({'fields': desired['fields'], 'maintainers': len(desired['maintainers']),
                          'testers': len(desired['testers'])}, ensure_ascii=False))
        return
    bc.require(os.environ.get('BANK_COMMUNITY_PROJECT_ENABLED') == 'true', 'Project writes disabled')
    bc.require(os.environ.get('BANK_PROJECT_TOKEN'), 'Project App token missing')
    number = int(os.environ['BANK_COMMUNITY_PROJECT_NUMBER'])
    bc.require(number > 0, 'invalid Project number')
    print(sync(issue, desired, number, repo))


if __name__ == '__main__':
    try:
        main()
    except (ValueError, KeyError, TypeError, OSError, subprocess.SubprocessError):
        sys.exit('Bank Community Project routing failed; check configuration and retry.')
