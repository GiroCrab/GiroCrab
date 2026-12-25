#!/usr/bin/env bash
# Tests must not compare rendered pictures: the same view is not reliably drawn into the same
# bytes, so such a test fails at random. Read what is drawn instead (DrawnContent.swift).
# A picture that is only written to a file carries "// picture: written to a file".
set -euo pipefail
cd "$(dirname "$0")/.."
if grep -rnE 'dataProvider|tiffRepresentation|\.pngData\(|\.jpegData\(|representation\(using:' GiroCrabApp/Tests --include='*.swift' \
  | grep -vE '\.write\(to|// picture: written to a file'; then
  echo "picture bytes in a test above: use DrawnContent(view) for texts and sizes, drawsColor(view) for colours (GiroCrabApp/Tests/GiroCrabUITests/DrawnContent.swift)"
  exit 1
fi
echo "lint-picture-tests: ok"
