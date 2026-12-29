"""The last step of linux-cache.yml deletes old Flatpak caches only once the new one is saved.

Runs the step as it stands in the workflow, with a fake `gh`: nothing reaches GitHub.
"""

import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import textwrap
import unittest


WORKFLOW = Path(__file__).resolve().parents[1] / ".github/workflows/linux-cache.yml"
MAIN = "refs/heads/main"
NEW = "flatpak-builder-x86_64-200-x86_64"

# Filters like the API: exact ref, key as a prefix. FAIL holds the numbers of the calls that fail,
# LATE the number of list calls that do not show the new cache yet.
GH = r"""#!/bin/bash
echo "${*//$'\n'/ }" >> calls
grep -qxF "$(wc -l < calls | tr -d ' ')" <<<"${FAIL// /$'\n'}" && { echo "HTTP 500" >&2; exit 1; }
[ "$1 $2" = "cache delete" ] && exit 0
[ "$1 $2" = "cache list" ] || exit 2
while [ $# -gt 0 ]; do
  case "$1" in --ref) ref=$2 ;; --key) key=$2 ;; --jq) query=$2 ;; esac
  shift
done
[ "$(grep -c '^cache list' calls)" -le "$LATE" ] && hidden=$NEW
jq --arg ref "$ref" --arg key "$key" --arg hidden "$hidden" \
  '[.[] | select(.ref == $ref and (.key | startswith($key)) and .key != $hidden)]' caches.json | jq -r "$query"
"""


def cache(number, key, ref=MAIN):
    return {"id": number, "key": key, "ref": ref}


OTHERS = [
    cache(1, "flatpak-builder-x86_64-100-x86_64"),
    cache(2, "flatpak-builder-x86_64-0a1b2c-x86_64"),  # from before this workflow
    cache(3, "flatpak-builder-aarch64-0a1b2c-aarch64"),
    cache(4, "v0-rust-debian-ccache-amd64"),
    cache(5, "flatpak-builder-x86_64-90-x86_64", "refs/pull/1/merge"),
]


class DropOldTests(unittest.TestCase):
    def setUp(self):
        self.workflow = WORKFLOW.read_text(encoding="utf-8")

    def drop_old(self, *caches, fail="", late=0):
        """Exit code, output, ids of the deleted caches, all calls of `gh`."""
        step = self.workflow.split("- name: Delete older Flatpak builds of main\n", 1)[1]
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "step.sh").write_text(textwrap.dedent(step.split("run: |\n", 1)[1]), encoding="utf-8")
            (root / "caches.json").write_text(json.dumps(OTHERS + list(caches)), encoding="utf-8")
            (root / "bin").mkdir()
            for name, script in (("gh", GH), ("sleep", '#!/bin/bash\n')):
                (root / "bin" / name).write_text(script, encoding="utf-8")
                (root / "bin" / name).chmod(0o755)
            env = {"PATH": f"{root / 'bin'}:{os.environ['PATH']}", "SAVED": NEW, "NEW": NEW,
                   "FAIL": fail, "LATE": str(late)}
            result = subprocess.run(["bash", "-e", "step.sh"], cwd=root, env=env, text=True,
                                    stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
            calls = (root / "calls").read_text(encoding="utf-8").splitlines()
        deleted = [int(c.split()[2]) for c in calls if c.startswith("cache delete")]
        return result.returncode, result.stdout, deleted, calls

    def test_saved(self):
        code, output, deleted, calls = self.drop_old(cache(9, NEW))
        self.assertEqual((code, sorted(deleted)), (0, [1, 2]), output)
        self.assertIn(f"--key {NEW} ", calls[0])
        self.assertEqual(len(calls), 4)

    def test_listed_late(self):
        code, output, deleted, _ = self.drop_old(cache(9, NEW), late=4)
        self.assertEqual((code, sorted(deleted)), (0, [1, 2]), output)

    def test_not_saved(self):
        for name, caches in {
            "missing": [],
            "other branch": [cache(9, NEW, "refs/heads/probe")],
            "only the same prefix": [cache(9, NEW + "-more")],
        }.items():
            with self.subTest(name):
                code, output, deleted, calls = self.drop_old(*caches)
                self.assertEqual((code, deleted, len(calls)), (1, [], 5), output)
                self.assertIn(f"::error::{NEW} is missing (not saved, or evicted", output)

    def test_api_error(self):
        code, output, deleted, _ = self.drop_old(cache(9, NEW), fail="1 2 3 4 5")
        self.assertEqual((code, deleted), (1, []), output)
        self.assertIn("::error::The list of caches could not be read, nothing deleted", output)
        # A single error passes; one in the list of what to delete stops before deleting.
        self.assertEqual(self.drop_old(cache(9, NEW), fail="1")[0], 0)
        code, output, deleted, _ = self.drop_old(cache(9, NEW), fail="2")
        self.assertEqual((code, deleted), (1, []), output)

    def test_failed_delete_is_reported(self):
        code, output, deleted, _ = self.drop_old(cache(9, NEW), fail="3")
        self.assertEqual((code, sorted(deleted)), (1, [1, 2]), output)

    def test_checks_the_key_of_the_build(self):
        """The action appends the architecture to its key; the check runs after the build."""
        key = re.search(r"^ +cache-key: (.+)$", self.workflow, re.M)[1]
        self.assertIn(f"          SAVED: {key}-x86_64\n", self.workflow)
        self.assertIn("  drop-old:\n    needs: flatpak\n", self.workflow)


if __name__ == "__main__":
    unittest.main()
