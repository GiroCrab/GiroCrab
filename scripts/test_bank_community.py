"""Pure tests; no GitHub credentials, HTTP calls or real bank/customer data."""
import copy
import datetime as dt
import json
import subprocess
import tempfile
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

    def test_hidden_route_and_visible_route_after_comment(self):
        for body in [
            '<!--\n### Bank / Konnektor\nfints:12030000\n-->',
            '<!-- unclosed\n### Bank / Konnektor\nfints:12030000',
            '### Bank / Konnektor\n<!--\nfints:12030000\n-->',
            '<!--\n```\n-->\n### Diagnose\nfints:12030000',
        ]:
            self.assertIsNone(bc.explicit_route(body, self.routes), body)
        for body in [
            '<!--\n### Bank / Konnektor\nmatrix:ING\n-->\n### Bank / Konnektor\nfints:12030000',
            '### Bank / Konnektor\n<!--\nignored\n-->\nfints:12030000',
            '```text\n<!-- unclosed literal\n```\n### Bank / Konnektor\nfints:12030000',
        ]:
            self.assertEqual(bc.explicit_route(body, self.routes)['id'], 'fints:12030000', body)

    def test_inline_code_comment_delimiter_is_literal(self):
        heading = '### Bank / Konnektor\nfints:12030000'
        for prefix in ['An example: `<!--`\n', 'An example: ``a ` <!-- b``\n',
                       'An example: `<!--` <!-- actual comment -->\n']:
            self.assertEqual(bc.explicit_route(prefix + heading, self.routes)['id'], 'fints:12030000')
        for prefix in ['An example: `unmatched <!--\n', 'An example: \\`<!--`\n',
                       'An example: `<!--` then <!--\n']:
            self.assertIsNone(bc.explicit_route(prefix + heading + '\n-->', self.routes))

    def test_unmatched_inline_comment_does_not_hide_root_field(self):
        heading = '### Bank / Konnektor\nfints:12030000'
        for prefix in ['Text <!--\n', 'Text <!--\n\n', 'Text <!--\nhidden?\n\n',
                       'Text <!-- multi\nline comment -->\n\n']:
            self.assertEqual(bc.explicit_route(prefix + heading, self.routes)['id'], 'fints:12030000')
        # A document-level opener and a possibly hidden field stay fail-closed.
        for body in ['<!--\n' + heading, 'Text <!--\n' + heading + '\n-->']:
            self.assertIsNone(bc.explicit_route(body, self.routes))

    def test_directory_route_lookup(self):
        self.assertEqual(bc.explicit_route('### Bank / Konnektor\nfints:12030000', self.routes)['id'], 'fints:12030000')
        self.assertEqual(bc.explicit_route('### Bank / Konnektor\nDKB (Deutsche Kreditbank) | fints', self.routes)['id'], 'fints:12030000')
        route = next(r for r in self.routes.values() if r['id'].startswith('enablebanking:'))
        self.assertEqual(bc.explicit_route('### Bank / Konnektor\n' + route['id'], self.routes), route)

    def test_paypal_requires_explicit_route(self):
        heading = '### Bank / Konnektor\n'
        for value in ('PayPal', 'PAYPAL'):
            self.assertIsNone(bc.explicit_route(heading + value, self.routes), value)
        for value, route_id in [('paypal', 'paypal'), ('PayPal | paypal', 'paypal'),
                                ('matrix:PayPal (DE)', 'matrix:PayPal (DE)'),
                                ('PayPal (DE)', 'matrix:PayPal (DE)'),
                                ('PayPal (DE) | enablebanking', 'matrix:PayPal (DE)'),
                                ('enablebanking:DE:PayPal', 'matrix:PayPal (DE)')]:
            self.assertEqual(bc.explicit_route(heading + value, self.routes)['id'], route_id)

    def test_outreach_history_uses_comment_creation_not_issue_creation(self):
        now = dt.datetime(2026, 12, 26, 12, tzinfo=dt.timezone.utc)
        old_issue = {'number': 4, 'created_at': '2025-01-01T00:00:00Z'}
        def comment(date, login=ic.BOT):
            return {'user': {'login': login}, 'body': ic.INVITE, 'created_at': date}
        for comments, expected in [
            ([comment('2026-12-25T00:00:00Z')], True),
            ([comment('2026-11-26T12:00:00Z')], True),
            ([comment('2026-11-26T11:59:59Z')], False),
            ([comment('2026-12-25T00:00:00Z', 'example-user')], False),
        ]:
            with mock.patch.object(ic, 'api', side_effect=[[old_issue], comments, []]) as pages:
                self.assertEqual(ic.outreach_history('owner/repo', 'example-user', 5, now), (expected, False))
                query = pages.call_args_list[0].args[0]
                self.assertIn('since=2026-11-26T12%3A00%3A00Z', query)
                self.assertIn('creator=example-user', query)

    def test_open_applications_exclude_pull_requests(self):
        now = dt.datetime(2026, 12, 26, tzinfo=dt.timezone.utc)
        application = {'number': 6, 'title': '[Bank Community] Example'}
        with mock.patch.object(ic, 'api', side_effect=[[], [application]]):
            self.assertEqual(ic.outreach_history('owner/repo', 'example-user', 5, now), (False, True))
        with mock.patch.object(ic, 'api', side_effect=[[], [{**application, 'pull_request': { 'url': 'example'}}]]):
            self.assertEqual(ic.outreach_history('owner/repo', 'example-user', 5, now), (False, False))

    def test_renamed_application_detected_by_label_or_form(self):
        now = dt.datetime(2026, 12, 26, tzinfo=dt.timezone.utc)
        form_body = '### Bank / Konnektor\nfints:12030000\n### Rolle / Role\nBank Tester\n### Freiwillige Teilnahme / Voluntary participation\n- [x] Consent'
        for application in [
            {'number': 6, 'title': 'Edited title', 'labels': [{'name': ic.VOLUNTEER_LABEL}]},
            {'number': 6, 'title': 'Edited title', 'body': form_body},
        ]:
            with mock.patch.object(ic, 'api', side_effect=[[], [application]]):
                self.assertEqual(ic.outreach_history('owner/repo', 'example-user', 5, now), (False, True))
            self.assertFalse(ic.volunteer_application({**application, 'pull_request': {'url': 'example'}}))
        self.assertFalse(ic.volunteer_application({'title': '[BUG] Test', 'body': '### Rolle / Role'}))
        template = (bc.ROOT / '.github/ISSUE_TEMPLATE/bank-volunteer.yml').read_text()
        self.assertIn('labels: ["' + ic.VOLUNTEER_LABEL + '"]', template)
        for field in ic.VOLUNTEER_FIELDS:
            self.assertIn('label: ' + field.removeprefix('### '), template)

    def test_quoted_application_does_not_suppress_bug_welcome(self):
        form = '### Rolle / Role\nBank Tester\n### Freiwillige Teilnahme / Voluntary participation\n- [x] Consent'
        for body in ['```text\n' + form + '\n```', '<!--\n' + form + '\n-->',
                     '\n'.join('    ' + line for line in form.splitlines()),
                     '\n'.join('> ' + line for line in form.splitlines())]:
            self.assertFalse(ic.volunteer_application({'title': 'Example', 'body': body}))
        # A visible pasted form also cannot suppress the original bug welcome.
        with tempfile.TemporaryDirectory() as directory:
            event = Path(directory) / 'event.json'
            for body in ['```text\n' + form + '\n```', form]:
                issue = {'number': 5, 'state': 'open', 'title': '[BUG] Example', 'body': body,
                         'user': {'login': 'example-user', 'type': 'User'}, 'author_association': 'NONE'}
                event.write_text(json.dumps({'issue': issue}))
                env = {'GITHUB_EVENT_PATH': str(event), 'GH_REPO': 'owner/repo', 'BANK_COMMUNITY_ENABLED': 'false'}
                with mock.patch.dict(ic.os.environ, env), mock.patch.object(ic, 'pages', return_value=[]), mock.patch.object(ic, 'gh', side_effect=['[{"number":5}]', '[]', '']) as gh:
                    ic.main()
                    self.assertEqual(gh.call_args.args[:4], ('issue', 'comment', '5', '--body'))
                    self.assertIn('Interaktive Mitbau-Anleitung', gh.call_args.args[4])
            issue['body'] = '```text\n' + form + '\n```\n### Bank / Konnektor\nfints:12030000'
            event.write_text(json.dumps({'issue': issue}))
            env['BANK_COMMUNITY_ENABLED'] = 'true'
            with mock.patch.dict(ic.os.environ, env), mock.patch.object(ic, 'pages', return_value=[]), mock.patch.object(ic, 'api', return_value=issue), mock.patch.object(ic.bc, 'load', return_value=(self.routes, self.data())), mock.patch.object(ic, 'outreach_history', return_value=(False, False)), mock.patch.object(ic, 'gh', side_effect=['[{"number":5}]', '[]', '', '']) as gh:
                ic.main()
                self.assertEqual(gh.call_args_list[2].args, ('issue', 'edit', '5', '--add-label', 'bank-related'))
                self.assertIn('Interaktive Mitbau-Anleitung', gh.call_args.args[4])
                self.assertIn(ic.INVITE, gh.call_args.args[4])

    def test_routing_retry_after_welcome_does_not_duplicate_comment(self):
        issue = {'number': 5, 'state': 'open', 'title': '[BUG] Example', 'body': '### Bank / Konnektor\nfints:12030000',
                 'user': {'login': 'example-user', 'type': 'User'}, 'author_association': 'CONTRIBUTOR'}
        welcome = {'user': {'login': ic.BOT}, 'body': ic.MARKER}
        with tempfile.TemporaryDirectory() as directory:
            event = Path(directory) / 'event.json'
            event.write_text(json.dumps({'issue': issue}))
            env = {'GITHUB_EVENT_PATH': str(event), 'GH_REPO': 'owner/repo', 'BANK_COMMUNITY_ENABLED': 'true'}
            with mock.patch.dict(ic.os.environ, env), mock.patch.object(ic.bc, 'load', return_value=(self.routes, self.data())), mock.patch.object(ic, 'api', return_value=issue):
                with mock.patch.object(ic, 'pages', return_value=[]), mock.patch.object(ic, 'outreach_history', return_value=(False, False)), mock.patch.object(ic, 'gh', side_effect=[subprocess.CalledProcessError(1, 'gh'), '']) as gh:
                    with self.assertRaises(SystemExit):
                        ic.main()
                    self.assertEqual(gh.call_args_list[0].args, ('issue', 'edit', '5', '--add-label', 'bank-related'))
                    self.assertEqual(gh.call_args_list[1].args[:4], ('issue', 'comment', '5', '--body'))
                with mock.patch.object(ic, 'pages', side_effect=[[welcome], []]), mock.patch.object(ic, 'gh', return_value='') as gh, mock.patch.object(ic, 'outreach_history') as history:
                    ic.main()
                    gh.assert_called_once_with('issue', 'edit', '5', '--add-label', 'bank-related')
                    history.assert_not_called()

    def test_markdown_fences_require_valid_closers_and_root_field(self):
        heading = '### Bank / Konnektor\nfints:12030000'
        for body in [
            '```\n```python\n' + heading + '\n```',
            '```\n    ```\n' + heading + '\n```',
            '- list\n    ```\n    ### Bank / Konnektor\n    fints:12030000\n    ```',
            '- outer\n  - inner\n  ### Bank / Konnektor\n  fints:12030000',
            '- ```\n  ### Bank / Konnektor\n  fints:12030000\n  ```',
            '- item\n\t```\n  ### Bank / Konnektor\n  fints:12030000\n  ```',
        ]:
            self.assertIsNone(bc.explicit_route(body, self.routes), body)
        for body in [
            '    ```\n' + heading,
            '```\n````   \n' + heading,
            '- list\n    ```\n    ### Bank / Konnektor\n    matrix:ING\n    ```\n' + heading,
            '- item\n\t```\n  ### Bank / Konnektor\n  matrix:ING\n  ```\n' + heading,
        ]:
            self.assertEqual(bc.explicit_route(body, self.routes)['id'], 'fints:12030000', body)

    def test_history_budget_bounds_pagination(self):
        with mock.patch.object(ic, 'api', return_value=[1] * 100) as api, mock.patch.object(ic.time, 'monotonic', return_value=10):
            with self.assertRaises(TimeoutError):
                list(ic.bounded_history_pages('unused?per_page=100', {'requests': 2, 'deadline': 20}))
            self.assertEqual(api.call_count, 2)
            self.assertIn('page=2', api.call_args.args[0])
            self.assertEqual(api.call_args.kwargs['timeout'], 10)
        with mock.patch.object(ic, 'api') as api, mock.patch.object(ic.time, 'monotonic', return_value=20):
            with self.assertRaises(TimeoutError):
                list(ic.bounded_history_pages('unused', {'requests': 20, 'deadline': 20}))
            api.assert_not_called()

    def test_manual_label_removal_respected(self):
        issue = {'number': 5, 'labels': []}
        route = self.routes['fints:12030000']
        with mock.patch.object(ic, 'pages', return_value=[{'event': 'unlabeled', 'label': {'name': 'bank-related'}}]), mock.patch.object(ic, 'gh') as gh:
            self.assertFalse(ic.reconcile_route('owner/repo', issue, route))
            gh.assert_not_called()

    def test_label_history_failure_preserves_welcome_and_signals_retry(self):
        issue = {'number': 5, 'state': 'open', 'title': '[BUG] Example',
                 'body': '### Bank / Konnektor\nfints:12030000',
                 'user': {'login': 'example-user', 'type': 'User'}, 'author_association': 'NONE'}
        with tempfile.TemporaryDirectory() as directory:
            event = Path(directory) / 'event.json'
            event.write_text(json.dumps({'issue': issue}))
            env = {'GITHUB_EVENT_PATH': str(event), 'GH_REPO': 'owner/repo', 'BANK_COMMUNITY_ENABLED': 'true'}
            with mock.patch.dict(ic.os.environ, env), mock.patch.object(ic.bc, 'load', return_value=(self.routes, self.data())), mock.patch.object(ic, 'api', return_value=issue):
                for error in [subprocess.CalledProcessError(1, 'gh'), ValueError('bad history')]:
                    with mock.patch.object(ic, 'pages', side_effect=[[], error]), mock.patch.object(ic, 'outreach_history') as history, mock.patch.object(ic, 'gh', side_effect=['[{"number":5}]', '[]', '']) as gh:
                        with self.assertRaisesRegex(SystemExit, 'routing incomplete'):
                            ic.main()
                        history.assert_not_called()
                        self.assertEqual(gh.call_count, 3)
                        self.assertEqual(gh.call_args.args[:4], ('issue', 'comment', '5', '--body'))
                        self.assertIn('Interaktive Mitbau-Anleitung', gh.call_args.args[4])
                        self.assertNotIn(ic.INVITE, gh.call_args.args[4])
                welcome = {'user': {'login': ic.BOT}, 'body': ic.MARKER}
                with mock.patch.object(ic, 'pages', side_effect=[[welcome], []]), mock.patch.object(ic, 'gh', return_value='') as gh, mock.patch.object(ic, 'outreach_history') as history:
                    ic.main()
                    gh.assert_called_once_with('issue', 'edit', '5', '--add-label', 'bank-related')
                    history.assert_not_called()

    def test_current_issue_read_failure_is_retryable(self):
        issue = {'number': 5, 'state': 'open', 'title': '[BUG] Example',
                 'body': '### Bank / Konnektor\nfints:12030000',
                 'user': {'login': 'example-user', 'type': 'User'}, 'author_association': 'NONE'}
        with tempfile.TemporaryDirectory() as directory:
            event = Path(directory) / 'event.json'
            event.write_text(json.dumps({'issue': issue}))
            env = {'GITHUB_EVENT_PATH': str(event), 'GH_REPO': 'owner/repo', 'BANK_COMMUNITY_ENABLED': 'true'}
            with mock.patch.dict(ic.os.environ, env), mock.patch.object(ic.bc, 'load', return_value=(self.routes, self.data())):
                for response in [subprocess.CalledProcessError(1, 'gh'), ValueError('bad JSON'), {}]:
                    with mock.patch.object(ic, 'pages', return_value=[]), mock.patch.object(ic, 'api', side_effect=[response]), mock.patch.object(ic, 'outreach_history') as history, mock.patch.object(ic, 'gh', side_effect=['[{"number":5}]', '[]', '']) as gh:
                        with self.assertRaisesRegex(SystemExit, 'routing incomplete'):
                            ic.main()
                        history.assert_not_called()
                        self.assertEqual(gh.call_count, 3)
                        self.assertEqual(gh.call_args.args[:4], ('issue', 'comment', '5', '--body'))
                        self.assertIn('Interaktive Mitbau-Anleitung', gh.call_args.args[4])
                        self.assertNotIn(ic.INVITE, gh.call_args.args[4])
                welcome = {'user': {'login': ic.BOT}, 'body': ic.MARKER}
                with mock.patch.object(ic, 'pages', side_effect=[[welcome], []]), mock.patch.object(ic, 'api', return_value=issue), mock.patch.object(ic, 'gh', return_value='') as gh, mock.patch.object(ic, 'outreach_history') as history:
                    ic.main()
                    gh.assert_called_once_with('issue', 'edit', '5', '--add-label', 'bank-related')
                    history.assert_not_called()

    def test_stale_open_event_and_history_failure_preserve_welcome(self):
        issue = {'number': 5, 'state': 'open', 'title': '[BUG] Example', 'body': '### Bank / Konnektor\nfints:12030000',
                 'user': {'login': 'example-user', 'type': 'User'}, 'author_association': 'NONE'}
        with tempfile.TemporaryDirectory() as directory:
            event = Path(directory) / 'event.json'
            event.write_text(json.dumps({'issue': issue}))
            env = {'GITHUB_EVENT_PATH': str(event), 'GH_REPO': 'owner/repo', 'BANK_COMMUNITY_ENABLED': 'true'}
            for current, expected_calls in [({**issue, 'body': ''}, 3), (issue, 4)]:
                with mock.patch.dict(ic.os.environ, env), mock.patch.object(ic.bc, 'load', return_value=(self.routes, self.data())), mock.patch.object(ic, 'pages', return_value=[]), mock.patch.object(ic, 'api', return_value=current), mock.patch.object(ic, 'outreach_history', side_effect=TimeoutError), mock.patch.object(ic, 'gh', side_effect=['[{"number":5}]', '[]'] + ([''] if expected_calls == 4 else []) + ['']) as gh:
                    ic.main()
                    self.assertEqual(gh.call_count, expected_calls)
                    self.assertEqual(gh.call_args.args[:4], ('issue', 'comment', '5', '--body'))
                    self.assertIn('Interaktive Mitbau-Anleitung', gh.call_args.args[4])
                    self.assertNotIn(ic.INVITE, gh.call_args.args[4])

    def test_live_bug_title_controls_routing_on_rerun(self):
        opened = {'number': 5, 'state': 'open', 'title': 'Example without prefix',
                  'body': '### Bank / Konnektor\nfints:12030000',
                  'user': {'login': 'example-user', 'type': 'User'}, 'author_association': 'NONE'}
        welcome = {'user': {'login': ic.BOT}, 'body': ic.MARKER}
        with tempfile.TemporaryDirectory() as directory:
            event = Path(directory) / 'event.json'
            event.write_text(json.dumps({'issue': opened}))
            env = {'GITHUB_EVENT_PATH': str(event), 'GH_REPO': 'owner/repo', 'BANK_COMMUNITY_ENABLED': 'true'}
            with mock.patch.dict(ic.os.environ, env), mock.patch.object(ic.bc, 'load', return_value=(self.routes, self.data())):
                for current, expected in [({**opened, 'title': '[BUG] Example'}, True), (opened, False)]:
                    with mock.patch.object(ic, 'api', return_value=current), mock.patch.object(ic, 'pages', side_effect=[[welcome], []]), mock.patch.object(ic, 'gh', return_value='') as gh, mock.patch.object(ic, 'outreach_history') as history:
                        ic.main()
                        if expected:
                            gh.assert_called_once_with('issue', 'edit', '5', '--add-label', 'bank-related')
                        else:
                            gh.assert_not_called()
                        history.assert_not_called()

    def test_author_queue_preserves_pending_runs(self):
        workflow = (bc.ROOT / '.github/workflows/issue-ai-invite.yml').read_text()
        self.assertIn('group: issue-welcome-${{ github.event.issue.user.id }}', workflow)
        self.assertIn('queue: max', workflow)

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


class DirectoryTwinTests(unittest.TestCase):
    def test_both_ids_of_a_bank_are_one_route(self):
        routes = bc.catalog()
        for value in ('matrix:ING', 'fints:50010517', 'ING', 'ING | fints'):
            body = f'### Bank / Konnektor\n\n{value}\n'
            self.assertEqual(bc.explicit_route(body, routes)['id'], 'matrix:ING', value)
        self.assertNotIn('fints:50010517', routes)

    def test_extra_marker_keeps_the_page(self):
        start, end = '<!-- sync:bank-community:start -->', '<!-- sync:bank-community:end -->'
        with self.assertRaises(ValueError):
            bc.render_site({'connections': [], 'as_of': '2026-01-01'}, f'{start}keep{start}{end}')


if __name__ == '__main__':
    unittest.main()
