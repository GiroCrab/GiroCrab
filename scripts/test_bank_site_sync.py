"""Website sync: simulated GitHub calls only, no live writes."""
import base64
import os
from pathlib import Path
import sys
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bank_site_sync as site

SOURCE, BASE, TREE, COMMIT = (c * 40 for c in 'abcd')
PAGE = '<header>Keep me</header>\n<!-- sync:bank-community:start -->old<!-- sync:bank-community:end -->\n<footer>Keep me</footer>'


class WebsiteSync(unittest.TestCase):
    def simulate(self, page=PAGE, prs=None, refs=None, changed_head=False):
        self.writes = []
        self.site_reads = 0

        def api(path, payload=None):
            if payload is not None:
                self.writes.append((path, payload))
                return {'sha': TREE if path.endswith('/trees') else COMMIT}
            if path == site.SOURCE + '/git/ref/heads/main':
                return {'object': {'sha': SOURCE}}
            if path == site.SITE + '/git/ref/heads/main':
                self.site_reads += 1
                return {'object': {'sha': 'e' * 40 if changed_head and self.site_reads > 1 else BASE}}
            if '/contents/' in path:
                return {'type': 'file', 'encoding': 'base64', 'content': base64.b64encode(page.encode()).decode()}
            if '/pulls?' in path:
                return prs or []
            if '/matching-refs/' in path:
                return refs or []
            if path.endswith('/git/commits/' + BASE):
                return {'tree': {'sha': TREE}}
            self.fail('unexpected API call: ' + path)
        return mock.patch.object(site, 'api', side_effect=api)

    def test_preview_no_writes(self):
        with self.simulate():
            self.assertIn('dry-run', site.sync(SOURCE))
        self.assertEqual(self.writes, [])

    def test_disabled_apply_no_calls(self):
        with mock.patch.dict(os.environ, {'BANK_COMMUNITY_SITE_SYNC_ENABLED': 'false'}), mock.patch.object(site, 'api') as api:
            with self.assertRaises(ValueError):
                site.sync(SOURCE, True)
            api.assert_not_called()

    def test_draft_only_and_public_aggregate(self):
        with mock.patch.dict(os.environ, {'BANK_COMMUNITY_SITE_SYNC_ENABLED': 'true'}), self.simulate():
            self.assertIn('draft PR created', site.sync(SOURCE, True))
        self.assertEqual([p.rsplit('/', 1)[-1] for p, _ in self.writes], ['trees', 'commits', 'refs', 'pulls'])
        tree = self.writes[0][1]
        self.assertEqual(tree['base_tree'], TREE)
        self.assertEqual(len(tree['tree']), 1)
        self.assertEqual(tree['tree'][0]['path'], site.FILE)
        html = tree['tree'][0]['content']
        self.assertTrue(html.startswith('<header>Keep me</header>'))
        self.assertTrue(html.endswith('<footer>Keep me</footer>'))
        self.assertNotIn('participants', html)
        self.assertEqual(self.writes[1][1]['parents'], [BASE])
        self.assertTrue(self.writes[2][1]['ref'].startswith('refs/heads/' + site.PREFIX))
        self.assertTrue(self.writes[3][1]['draft'])
        self.assertEqual(self.writes[3][1]['base'], 'main')

    def test_noop_when_current(self):
        routes, data = site.bc.load()
        with self.simulate(site.bc.render_site(site.bc.coverage(routes, data), PAGE)):
            self.assertIn('already current', site.sync(SOURCE))
        self.assertEqual(self.writes, [])

    def test_existing_pr_or_branch_or_moved_base(self):
        with mock.patch.dict(os.environ, {'BANK_COMMUNITY_SITE_SYNC_ENABLED': 'true'}):
            with self.simulate(prs=[{'head': {'repo': {'full_name': 'GiroCrab/girocrab.de'}, 'ref': site.PREFIX+'existing'}}]):
                self.assertIn('awaits review', site.sync(SOURCE, True))
            self.assertEqual(self.writes, [])
            for scenario in [{'refs': [{}]}, {'changed_head': True}, {'page': 'no marker'}]:
                with self.simulate(**scenario):
                    with self.assertRaises(ValueError):
                        site.sync(SOURCE, True)
                self.assertEqual(self.writes, [])


if __name__ == '__main__':
    unittest.main()
