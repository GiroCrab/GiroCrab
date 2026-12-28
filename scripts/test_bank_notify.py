"""Regression tests for targeted notifications and self-confirmation."""
import copy
import datetime as dt
import os
from pathlib import Path
import sys
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bank_notify as bn
import bank_community as bc
import issue_community as ic


class BankNotify(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.routes, cls.base = bc.load()

    def setUp(self):
        self.now = dt.datetime.now(dt.timezone.utc).replace(microsecond=0)
        self.data = copy.deepcopy(self.base)
        self.data['participants'] = {}
        self.issue = {'number': 42, 'state': 'open', 'title': '[BUG] Example',
                      'body': '### Bank / Konnektor\nfints:12030000', 'user': {'type': 'User'}}
        self.release = {'id': 42, 'tag_name': 'v1.2.3', 'draft': False,
                        'published_at': '2026-01-01T00:00:00Z', 'assets': [{'state': 'uploaded'}]}

    def member(self, login, age=0, status='active', route='fints:12030000'):
        self.data['participants'][login] = {'status': status, 'assignments': [
            {'role': 'tester', 'connection': route, 'platforms': ['linux'],
             'last_confirmed': (self.now.date() - dt.timedelta(days=age)).isoformat()}]}

    def comment(self, login, body, age=0, typ='User', edited=False):
        created = (self.now - dt.timedelta(days=age)).isoformat()
        return {'user': {'login': login, 'type': typ}, 'body': body, 'created_at': created,
                'updated_at': self.now.isoformat() if edited else created}

    def test_test_request_only_active_exact_route(self):
        self.member('example-one')
        self.member('example-paused', status='paused')
        self.member('example-old', age=91)
        self.member('example-other', route='matrix:ING')
        body, count = bn.test_request(self.issue, self.routes, self.data, self.release, [], self.now)
        self.assertEqual(count, 1)
        self.assertIn('@example-one', body)
        self.assertNotIn('@example-paused', body)
        self.assertNotIn('@example-other', body)
        self.assertNotIn('@example-old', body)
        self.assertIn('https://github.com/GiroCrab/GiroCrab/releases/tag/v1.2.3', body)
        self.assertIn('<!-- girocrab-bank-test:v1:42 -->', body)

    def test_release_must_be_official_published_with_asset(self):
        self.member('example-one')
        for change in [{'draft': True}, {'assets': []}, {'tag_name': 'https://other.invalid'}, {'published_at': None}]:
            with self.assertRaises(ValueError):
                bn.test_request(self.issue, self.routes, self.data, {**self.release, **change}, [], self.now)

    def test_same_release_deduplicated_and_other_release_cooldown(self):
        self.member('example-one')
        prior = self.comment(ic.BOT, '<!-- girocrab-bank-test:v1:42 -->', 1, 'Bot')
        for release in [self.release, {**self.release, 'id': 43}]:
            self.assertEqual(bn.test_request(self.issue, self.routes, self.data, release, [prior], self.now), ('', 0))
        old = self.comment(ic.BOT, prior['body'], 8, 'Bot')
        self.assertEqual(bn.test_request(self.issue, self.routes, self.data, self.release, [old], self.now), ('', 0))
        self.assertEqual(bn.test_request(self.issue, self.routes, self.data, {**self.release, 'id': 43}, [old], self.now)[1], 1)
        forged = self.comment('example-one', prior['body'])
        self.assertEqual(bn.test_request(self.issue, self.routes, self.data, self.release, [forged], self.now)[1], 1)

    def test_test_recipients_capped_and_rotation(self):
        for i in range(7):
            self.member(f'example-{i}')
        prior = self.comment(ic.BOT, '<!-- girocrab-bank-test:v1:41 --> @example-0 @example-1', 10, 'Bot')
        body, count = bn.test_request(self.issue, self.routes, self.data, self.release, [prior], self.now)
        self.assertEqual(count, 5)
        self.assertNotIn('@example-0', body)
        self.assertNotIn('@example-1', body)

    def test_activity_reminder_excludes_paused_inactive_recent_confirmed(self):
        for login, age, status in [('example-active', 0, 'active'), ('example-due', 91, 'active'),
                                   ('example-old', 181, 'active'), ('example-paused', 91, 'paused'),
                                   ('example-confirmed', 91, 'active'), ('example-reminded', 91, 'active')]:
            self.member(login, age, status)
        comments = [self.comment('example-confirmed', '/bank-confirm'),
                    self.comment(ic.BOT, bn.REMINDER + ' @example-reminded', 1, 'Bot')]
        body, count = bn.activity_reminder(self.data, comments, self.now)
        self.assertEqual(count, 1)
        self.assertIn('@example-due', body)
        self.assertNotIn('@example-confirmed', body)
        self.assertNotIn('@example-reminded', body)

    def test_confirmations_only_own_unedited_command_no_registry_mutation(self):
        for login in ['example-one', 'example-edited', 'example-quoted', 'example-paused']:
            self.member(login, 100, 'paused' if login == 'example-paused' else 'active')
        before = copy.deepcopy(self.data)
        comments = [self.comment('Example-One', '/bank-confirm', 1),
                    self.comment('example-edited', '/bank-confirm', 2, edited=True),
                    self.comment('example-quoted', '> /bank-confirm'),
                    self.comment('example-paused', '/bank-confirm'),
                    self.comment('not-registered', '/bank-confirm')]
        proposal, changed = bn.confirmations(self.data, comments, self.now.date())
        self.assertEqual(changed, 1)
        self.assertEqual(proposal['participants']['example-one']['assignments'][0]['last_confirmed'],
                         (self.now.date() - dt.timedelta(days=1)).isoformat())
        self.assertEqual(self.data, before)
        self.assertEqual(bn.confirmations(proposal, comments, self.now.date())[1], 0)

    def test_live_disabled_and_preview_does_not_send(self):
        self.member('example-one')
        with mock.patch.dict(os.environ, {'GH_REPO': 'GiroCrab/GiroCrab', 'BANK_COMMUNITY_NOTIFY_ENABLED': 'false'}), mock.patch.object(sys, 'argv', ['bank_notify.py', 'test', '--issue-number', '42', '--release-tag', 'v1.2.3', '--route-id', 'fints:12030000', '--apply']), mock.patch.object(ic, 'gh') as gh:
            with self.assertRaises(ValueError):
                bn.main()
            gh.assert_not_called()
        with mock.patch.dict(os.environ, {'GH_REPO': 'GiroCrab/GiroCrab'}), mock.patch.object(sys, 'argv', ['bank_notify.py', 'test', '--issue-number', '42', '--release-tag', 'v1.2.3', '--route-id', 'fints:12030000']), mock.patch.object(ic, 'api', side_effect=[self.issue, self.release]), mock.patch.object(ic, 'pages', return_value=[]), mock.patch.object(bc, 'load', return_value=(self.routes, self.data)), mock.patch.object(ic, 'gh') as gh, mock.patch('builtins.print') as output:
            bn.main()
            gh.assert_not_called()
            self.assertNotIn('example-one', output.call_args.args[0])

    def test_edited_route_is_not_notified(self):
        bn.check_route(self.issue, self.routes, 'fints:12030000')
        for route_id in ('matrix:ING', None):
            with self.assertRaises(ValueError):
                bn.check_route(self.issue, self.routes, route_id)


if __name__ == '__main__':
    unittest.main()
