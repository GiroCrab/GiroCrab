"""Project workflow tests: fake issues, fake API, no live writes."""
import copy
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bank_community as bc
import bank_project as bp


class BankProject(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.routes, cls.base = bc.load()

    def setUp(self):
        self.data = copy.deepcopy(self.base)
        date = bc.today().isoformat()
        self.data['participants'] = {
            'example-dev': {'status': 'active', 'assignments': [
                {'role': 'maintainer', 'adapter': 'fints', 'last_confirmed': date}]},
            'example-paused': {'status': 'paused', 'assignments': [
                {'role': 'maintainer', 'adapter': 'fints', 'last_confirmed': date}]},
            'example-tester': {'status': 'active', 'assignments': [
                {'role': 'tester', 'connection': 'fints:12030000', 'platforms': ['linux'], 'last_confirmed': date}]}}
        self.issue = {'number': 42, 'node_id': 'synthetic', 'state': 'open',
                      'title': '[BUG] Example', 'body': '### Bank / Konnektor\nfints:12030000',
                      'user': {'type': 'User'}, 'assignees': []}
        self.desired = bp.plan(self.issue, self.routes, self.data)

    def test_shared_adapter_specific_tester(self):
        self.assertEqual(self.desired['fields']['Connector'], 'fints')
        self.assertEqual(self.desired['fields']['Route ID'], 'fints:12030000')
        self.assertEqual(self.desired['maintainers'], ['example-dev'])
        self.assertEqual(self.desired['testers'], ['example-tester'])
        other = bp.plan({**self.issue, 'body': '### Bank / Konnektor\nmatrix:ING'}, self.routes, self.data)
        self.assertEqual(other['maintainers'], ['example-dev'])
        self.assertEqual(other['testers'], [])

    def test_no_route_for_unrelated_ambiguous_or_hidden_issue(self):
        for changes in [{'title': 'Feature'}, {'state': 'closed'}, {'pull_request': {'url': 'x'}},
                        {'body': '<!--\n### Bank / Konnektor\nfints:12030000\n-->'},
                        {'body': '### Bank / Konnektor\nunknown'}, {'user': {'type': 'Bot'}}]:
            self.assertIsNone(bp.plan({**self.issue, **changes}, self.routes, self.data))

    def test_preview_does_not_log_names_or_call_api(self):
        with tempfile.TemporaryDirectory() as d:
            fixture = Path(d) / 'issue.json'
            fixture.write_text(json.dumps(self.issue))
            with mock.patch.object(sys, 'argv', ['bank_project.py', '--issue-file', str(fixture)]), mock.patch.object(bc, 'load', return_value=(self.routes, self.data)), mock.patch.object(bp, 'graphql') as gql, mock.patch.object(bp.ic, 'api') as api, mock.patch('builtins.print') as output:
                bp.main()
                gql.assert_not_called()
                api.assert_not_called()
                result = json.loads(output.call_args.args[0])
                self.assertEqual(result['maintainers'], 1)
                self.assertEqual(result['testers'], 1)
                self.assertNotIn('example-', json.dumps(result))

    def test_project_field_validation_before_writes(self):
        result = {'organization': {'projectV2': {'id': 'project', 'fields': {
            'pageInfo': {'hasNextPage': False},
            'nodes': [{'id': n, 'name': n, 'dataType': 'TEXT'} for n in bp.FIELDS]}}}}
        with mock.patch.object(bp, 'graphql', return_value=result):
            self.assertEqual(bp.project_config(7), ('project', {n: n for n in bp.FIELDS}))
            result['organization']['projectV2']['fields']['nodes'][0]['dataType'] = 'SINGLE_SELECT'
            with self.assertRaises(ValueError):
                bp.project_config(7)

    def test_existing_or_partial_fields_are_preserved(self):
        desired = self.desired['fields']
        ids = {n: n for n in desired}
        current = {n: None for n in desired}
        current['Bank'] = desired['Bank']
        with mock.patch.object(bp, 'item_values', return_value=(False, current)), mock.patch.object(bp, 'graphql') as gql:
            self.assertTrue(bp.reconcile_fields('project', ids, 'item', desired))
            self.assertEqual([x.args[1]['field'] for x in gql.call_args_list], ['Route ID', 'Connector'])
        current['Bank'] = 'Manually triaged'
        with mock.patch.object(bp, 'item_values', return_value=(False, current)), mock.patch.object(bp, 'graphql') as gql:
            self.assertFalse(bp.reconcile_fields('project', ids, 'item', desired))
            gql.assert_not_called()
        with mock.patch.object(bp, 'item_values', return_value=(True, {})), mock.patch.object(bp, 'graphql') as gql:
            self.assertFalse(bp.reconcile_fields('project', ids, 'item', desired))
            gql.assert_not_called()

    def test_assignment_respects_existing_or_nonassignable(self):
        for latest, assignable, expected in [
            ({**self.issue, 'assignees': [{'login': 'manual'}]}, [], False),
            (self.issue, [{'login': 'other'}], False),
            (self.issue, [{'login': 'example-dev'}], True),
            ({**self.issue, 'body': 'changed'}, [{'login': 'example-dev'}], False),
        ]:
            with mock.patch.object(bp, 'project_config', return_value=('project', {})), mock.patch.object(bp, 'graphql', return_value={'addProjectV2ItemById': {'item': {'id': 'item'}}}), mock.patch.object(bp, 'reconcile_fields', return_value=True), mock.patch.object(bp.ic, 'api', side_effect=[self.issue, latest]), mock.patch.object(bp.ic, 'pages', return_value=assignable), mock.patch.object(bp.ic, 'gh') as gh:
                bp.sync(self.issue, self.desired, 7, 'GiroCrab/GiroCrab')
                if expected:
                    gh.assert_called_once_with('api', 'repos/GiroCrab/GiroCrab/issues/42/assignees', '-f', 'assignees[]=example-dev')
                else:
                    gh.assert_not_called()

    def test_issue_edited_before_routing_is_left_alone(self):
        for change in ({'state': 'closed'}, {'title': 'changed'}, {'body': 'changed'}):
            with mock.patch.object(bp.ic, 'api', return_value={**self.issue, **change}), mock.patch.object(bp, 'project_config') as config, mock.patch.object(bp, 'graphql') as gql:
                bp.sync(self.issue, self.desired, 7, 'GiroCrab/GiroCrab')
                config.assert_not_called()
                gql.assert_not_called()

    def test_live_write_requires_flag(self):
        with mock.patch.dict(os.environ, {'GH_REPO': 'GiroCrab/GiroCrab', 'BANK_COMMUNITY_PROJECT_ENABLED': 'false'}), mock.patch.object(sys, 'argv', ['bank_project.py', '--issue-number', '42', '--apply']), mock.patch.object(bp.ic, 'api', return_value=self.issue), mock.patch.object(bc, 'load', return_value=(self.routes, self.data)), mock.patch.object(bp, 'sync') as sync:
            with self.assertRaises(ValueError):
                bp.main()
            sync.assert_not_called()


if __name__ == '__main__':
    unittest.main()
