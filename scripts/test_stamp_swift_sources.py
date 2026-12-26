import importlib.util, os, tempfile, time, unittest

SPEC = importlib.util.spec_from_file_location(
    "stamp_swift_sources", os.path.join(os.path.dirname(__file__), "stamp-swift-sources.py")
)
stamp = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(stamp)


class StampTests(unittest.TestCase):
    def setUp(self):
        self.root = tempfile.TemporaryDirectory()
        self.addCleanup(self.root.cleanup)

    def time_of(self, name, content):
        path = os.path.join(self.root.name, "src", name)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w", encoding="utf-8") as f:
            f.write(content)
        stamp.stamp(self.root.name, ["src"])
        return os.stat(path).st_mtime_ns

    def test_same_content_gets_the_same_time(self):
        self.assertEqual(self.time_of("a.swift", "let a = 1"), self.time_of("deep/b.swift", "let a = 1"))

    def test_changed_content_of_the_same_length_gets_another_time(self):
        self.assertNotEqual(self.time_of("a.swift", "let a = 1"), self.time_of("a.swift", "let a = 2"))

    def test_time_is_in_the_past(self):
        for i in range(50):
            self.assertLess(self.time_of("a.swift", f"let a = {i}"), time.time_ns() - 10**9 * 86400)

    def test_missing_input_is_an_error(self):
        with self.assertRaises(FileNotFoundError):
            stamp.stamp(self.root.name, ["gone"])


if __name__ == "__main__":
    unittest.main()
