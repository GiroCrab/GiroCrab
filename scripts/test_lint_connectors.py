"""Exercise the connector document lint against synthetic source trees."""

import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent
CONNECTORS = "girocrab-core/src/connectors"
STORES_DOCUMENT = "fn fetch() { insert_doc(); }\n"


class LintConnectorsTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        scripts = self.root / "scripts"
        scripts.mkdir()
        shutil.copyfile(SCRIPTS / "sync_docs.py", scripts / "sync_docs.py")

    def write(self, name, text):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")

    def lint(self, files, *, module="sample", name="Sample Bank", kind="Sample", documents=False):
        catalog_kind = f"Some(ConnectorKind::{kind})" if kind else "None"
        capabilities = "Capability::Documents" if documents else "Capability::Balances"
        arm = f"ConnectorKind::{kind} => Box::new({module}::Connector)," if kind else "_ => unreachable!(),"
        self.write(f"{CONNECTORS}/catalog.rs", f"""
pub const BANK_MATRIX: &[MatrixEntry] = &[
    MatrixEntry {{
        name: "{name}",
        kind: {catalog_kind},
        interface: Interface::WebPortal,
        official: Some(false),
        capabilities: &[{capabilities}],
        status: Status::Verified,
        issues: &[],
    }},
];

fn make_connector_for(kind: ConnectorKind) -> Box<dyn Connector> {{
    match kind {{
        {arm}
    }}
}}
""")
        for path, text in files.items():
            self.write(f"{CONNECTORS}/{path}", text)
        # Satisfy the separate Core/FFI and UI wiring check.
        self.write("girocrab-core/src/wiring.rs", f"// catalog {module}\n")
        self.write("GiroCrabApp/Sources/Wiring.swift", f"// catalog {module}\n")
        # Satisfy the portal sheet check: one sheet that reports its import.
        self.write("GiroCrabApp/Sources/GiroCrabUI/WebLogin.swift", """
struct WebLoginContent: View {
    var body: some View { SampleSheet(connection: c) }
}

struct SampleSheet: View {
    func done() { webLoginImportedInSyncRun() }
}
""")
        return subprocess.run(
            ["bash", SCRIPTS / "lint-connectors.sh"], cwd=self.root, capture_output=True, text=True,
        )

    def assert_lint_passes(self, result):
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("OK: Jeder Konnektor", result.stdout)

    def assert_lint_fails(self, result, diagnostic):
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn(diagnostic, result.stdout)

    def test_storage_requires_documents_capability(self):
        result = self.lint({"sample.rs": STORES_DOCUMENT})
        self.assert_lint_fails(result, "sample: speichert Dokumente, aber keine BANK_MATRIX-Zeile")

    def test_documents_capability_requires_storage(self):
        result = self.lint({"sample.rs": "fn fetch() {}\n"}, documents=True)
        self.assert_lint_fails(result, "Sample Bank: Capability::Documents, aber kein Modul speichert Dokumente")

    def test_catalog_kind_maps_to_storage_module(self):
        self.assert_lint_passes(self.lint({"sample/document.rs": STORES_DOCUMENT}, documents=True))

    def test_standalone_document_source_maps_to_catalog_row(self):
        result = self.lint(
            {"consorsbank_archive.rs": STORES_DOCUMENT}, module="consorsbank_archive",
            name="Consorsbank (Online-Archiv, inoffiziell)", kind=None, documents=True,
        )
        self.assert_lint_passes(result)

    def test_test_only_storage_is_ignored(self):
        self.assert_lint_passes(self.lint({
            "sample.rs": "#[cfg(test)]\nmod tests {\n    fn storage() { insert_doc(); }\n}\n",
            "sample/import_tests.rs": STORES_DOCUMENT,
            "sample/tests/fixture.rs": STORES_DOCUMENT,
        }))

    def test_document_storage_exception_without_catalog_capability(self):
        result = self.lint({"equateplus.rs": STORES_DOCUMENT}, module="equateplus", kind="EquatePlus", name="EquatePlus")
        self.assert_lint_passes(result)

    def test_document_storage_exception_is_stale_with_catalog_capability(self):
        result = self.lint(
            {"equateplus.rs": STORES_DOCUMENT}, module="equateplus", kind="EquatePlus", name="EquatePlus", documents=True,
        )
        self.assert_lint_fails(result, "equateplus: Ausnahme nicht mehr noetig")
