"""Pure tests; no GitHub credentials, HTTP calls or real bank/customer data."""
import copy
import datetime as dt
import json
from pathlib import Path
import sys
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bank_community as bc
import issue_community as ic


class BankCommunity(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.routes, cls.base = bc.load()
        cls.as_of = bc.date(cls.base['coverage_as_of'])

    def data(self):
        data = copy.deepcopy(self.base)
        data['participants'] = {}
        return data

    def test_catalogue_shared_adapter_and_multi_route(self):
        self.assertEqual(self.routes['fints:12030000']['adapter'], 'fints')
        self.assertEqual(self.routes['matrix:ING']['adapter'], 'fints')
        self.assertEqual(self.routes['matrix:ING Business']['adapter'], 'enablebanking')
        self.assertNotEqual(self.routes['matrix:ING (Post-Box, inoffiziell)']['adapter'], 'fints')
        self.assertEqual(self.routes['traderepublic']['bank'], 'Trade Republic')
        self.assertGreater(len(self.routes), 2400)

    def test_empty_registry_has_no_personal_data(self):
        export = bc.coverage(self.routes, self.data())
        self.assertGreater(len(export['connections']), 50)
        self.assertLess(len(export['connections']), 100)
        self.assertNotIn('participants', export)
        self.assertNotIn('platforms', json.dumps(export))

    def test_coverage_counts_unique_roles_and_shared_maintainer(self):
        data = self.data()
        data['participants'] = {'example-dev': {'status': 'active', 'assignments': [
            {'role': 'maintainer', 'adapter': 'fints', 'last_confirmed': self.as_of.isoformat()},
            {'role': 'tester', 'connection': 'fints:12030000', 'platforms': ['macos', 'ios'], 'last_confirmed': self.as_of.isoformat()}]}}
        rows = {r['id']: r for r in bc.coverage(self.routes, data)['connections']}
        self.assertEqual(rows['fints:12030000']['active_testers'], 1)
        self.assertEqual(rows['matrix:ING']['active_maintainers'], 1)
        self.assertEqual(rows['matrix:ING']['active_testers'], 0)
        self.assertNotIn('example-dev', json.dumps(rows))
        self.assertIsNone(rows['fints']['active_testers'])

    def test_activity_boundaries(self):
        for age, expected in [(0, 'active'), (90, 'active'), (91, 'unconfirmed'), (180, 'unconfirmed'), (181, 'inactive')]:
            assignment = {'last_confirmed': (self.as_of - dt.timedelta(days=age)).isoformat()}
            self.assertEqual(bc.participation_status({'status': 'active'}, assignment, self.as_of), expected)
            self.assertEqual(bc.participation_status({'status': 'paused'}, assignment, self.as_of), 'paused')

    def test_route_requires_explicit_field_without_logs(self):
        self.assertEqual(bc.explicit_route('### Bank / Konnektor\n\nfints:12030000', self.routes)['id'], 'fints:12030000')
        self.assertEqual(bc.explicit_route('### Bank / Connector\n\nTrade Republic | traderepublic', self.routes)['id'], 'traderepublic')
        for body in ['Trade Republic', '### Bank / Konnektor\n\n_No response_', '```\n### Bank / Konnektor\n\nfints:12030000\n```',
                     '### Bank / Konnektor\n\nunknown', '### Bank / Konnektor\n\nfints:12030000\n### Bank / Konnektor\n\nmatrix:ING',
                     '### Bank / Konnektor\n\n<!-- optional -->\n\n### Diagnose\nTrade Republic']:
            self.assertIsNone(bc.explicit_route(body, self.routes), body)

    def test_invites_only_nonparticipants_when_needed(self):
        data = self.data()
        route = self.routes['traderepublic']
        self.assertIn(ic.INVITE, bc.invitation(data, route, 'example-new', self.as_of))
        self.assertEqual('', bc.invitation(data, route, 'example-new', self.as_of, recent=True))
        self.assertEqual('', bc.invitation(data, route, 'example-new', self.as_of, pending=True))
        self.assertEqual('', bc.invitation(data, None, 'example-new', self.as_of))
        for status in ('active', 'paused'):
            data['participants'] = {'Example-New': {'status': status, 'assignments': []}}
            self.assertEqual('', bc.invitation(data, route, 'example-new', self.as_of))

    def test_site_export_escapes_bank_names_and_no_names(self):
        export = bc.coverage(self.routes, self.data())
        export['connections'][0]['bank'] = '<script>alert(1)</script>'
        page = '<!-- sync:bank-community:start -->old<!-- sync:bank-community:end -->'
        result = bc.render_site(export, page)
        self.assertIn('&lt;script&gt;', result)
        self.assertNotIn('<script>', result)
        self.assertEqual(result, bc.render_site(export, result))

    def test_welcome_preserves_ai_policy_and_deduplicates(self):
        self.assertTrue(ic.eligible_ai({'author_association': 'NONE'}, 'example-user', True, True))
        self.assertFalse(ic.eligible_ai({'author_association': 'CONTRIBUTOR'}, 'example-user', True, True))
        self.assertFalse(ic.eligible_ai({'author_association': 'NONE'}, 'example-user', False, True))
        self.assertTrue(ic.previous_ai_invite([{'user': {'login': ic.BOT}, 'body': ic.MARKER}]))
        self.assertFalse(ic.previous_ai_invite([{'user': {'login': 'example-user'}, 'body': ic.MARKER}]))
        body = ic.comment_payload({}, ic.render_ai('example-user', 42), '\n\nBank invite')
        self.assertIn('Interaktive Mitbau-Anleitung', body)
        self.assertIn('Bank invite', body)
        self.assertEqual(body.count(ic.MARKER), 1)
        self.assertEqual('', ic.comment_payload({}, '', ''))

    def test_gh_paginated_comments_are_parsed_as_data(self):
        with mock.patch.object(ic, 'gh', return_value='[{"id": 1}]\n[{"id": 2}]\n'):
            self.assertEqual(ic.pages('unused'), [{'id': 1}, {'id': 2}])

    def test_invite_missing_coverage_only(self):
        data = self.data()
        for i in range(3):
            data['participants'][f'example-{i}'] = {'status': 'active', 'assignments': [
                {'role': 'maintainer', 'adapter': 'traderepublic', 'last_confirmed': self.as_of.isoformat()},
                {'role': 'tester', 'connection': 'traderepublic', 'platforms': ['macos'], 'last_confirmed': self.as_of.isoformat()}]}
        self.assertEqual(bc.invitation(data, self.routes['traderepublic'], 'new-user', self.as_of), '')

    def test_strict_json_rejects_duplicate_keys(self):
        with self.assertRaises(ValueError):
            json.loads('{"a":1,"a":2}', object_pairs_hook=bc.strict_object)


if __name__ == '__main__':
    unittest.main()
