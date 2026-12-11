"""Release guard and package checks, using a fictitious FinTS registration."""

import os
from pathlib import Path
import subprocess
import tempfile
import unittest


SCRIPT = Path(__file__).with_name("fints-registrierung.sh").resolve()
PRODUCT = "FICTITIOUSFINTSID12345678"
MASK = b"girocrab-fints-product-id-mask"
MASKED = bytes(b ^ MASK[i] ^ i for i, b in enumerate(PRODUCT.encode()))


class RegistrationChecks(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)

    def check_guard(self, command, *args, value=PRODUCT, success=True):
        env = os.environ.copy()
        env.update(XDG_DATA_HOME=str(self.root / "data"), XDG_CACHE_HOME=str(self.root / "cache"))
        env["FINTS_PRODUCT_ID_KEYCHAIN_SERVICE"] = "GiroCrab synthetic test fixture"
        if value is None:
            env.pop("GIROCRAB_FINTS_PRODUCT_ID", None)
        else:
            env["GIROCRAB_FINTS_PRODUCT_ID"] = value
        result = subprocess.run(
            [SCRIPT, command, *args], env=env, cwd=self.root,
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
        )
        self.assertNotIn(PRODUCT, result.stdout)
        if value and value.strip():
            self.assertNotIn(value.strip(), result.stdout)
        self.assertEqual(result.returncode == 0, success, result.stdout)


class GuardTests(RegistrationChecks):
    def test_require(self):
        for value in (None, " ", "TOO_SHORT", PRODUCT + "X"):
            with self.subTest(value=value):
                self.check_guard("require", value=value, success=False)
        self.check_guard("require", value=" \t" + PRODUCT + "\n")

    def test_binary(self):
        binary = self.root / "girocrab"
        for data, accepted in [(MASKED, True), (b"", False), (MASKED + PRODUCT.encode(), False)]:
            with self.subTest(accepted=accepted, size=len(data)):
                binary.write_bytes(data)
                self.check_guard("check-binary", binary, success=accepted)


class DebianTests(RegistrationChecks):
    def test_packaged_binary(self):
        stage = self.root / "stage"
        binary = stage / "usr/bin/girocrab"
        binary.parent.mkdir(parents=True)
        binary.write_bytes(MASKED)
        control = stage / "DEBIAN/control"
        control.parent.mkdir()
        control.write_text("Package: fixture\nVersion: 1\nArchitecture: all\n"
                           "Maintainer: Test <test@example.org>\nDescription: fixture\n")
        package = self.root / "test.deb"
        subprocess.run(["dpkg-deb", "--root-owner-group", "--build", stage, package], check=True)
        self.check_guard("check-deb", package)
        self.check_guard("check-deb", package, value="X" * 25, success=False)


class FlatpakTests(RegistrationChecks):
    def test_bundled_binary(self):
        app = "org.example.Fixture"
        stage = self.root / "stage"
        binary = stage / "files/bin/girocrab"
        binary.parent.mkdir(parents=True)
        binary.write_bytes(MASKED)
        (stage / "metadata").write_text(
            f"[Application]\nname={app}\nruntime=org.example.Platform/x86_64/1\n"
            "sdk=org.example.Sdk/x86_64/1\ncommand=girocrab\n"
        )
        repo = self.root / "repo"
        bundle = self.root / "test.flatpak"
        subprocess.run(["flatpak", "build-finish", stage], check=True)
        subprocess.run(["flatpak", "build-export", "--arch=x86_64", repo, stage], check=True)
        subprocess.run(["flatpak", "build-bundle", "--arch=x86_64", repo, bundle, app], check=True)
        self.check_guard("check-flatpak", bundle)
        self.check_guard("check-flatpak", bundle, value="X" * 25, success=False)
