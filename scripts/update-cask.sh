#!/bin/sh
# Points the Homebrew cask at a release. Run by the release workflow.
#   scripts/update-cask.sh 1.2.0 out      `out` holds both .dmg files
set -eu
cd "$(dirname "$0")/.."

sum() {
    shasum -a 256 "$2/Claude Tracker-$1.dmg" | cut -d ' ' -f 1
}
arm=$(sum "$1-aarch64" "$2")
intel=$(sum "$1-x86_64" "$2")
# A missing file must stop here rather than write an empty sum.
[ ${#arm} -eq 64 ] && [ ${#intel} -eq 64 ]

sed -i '' \
    -e "s/^  version \".*\"/  version \"$1\"/" \
    -e "s/arm:   \"[0-9a-f]*\"/arm:   \"$arm\"/" \
    -e "s/intel: \"[0-9a-f]*\"/intel: \"$intel\"/" \
    Casks/claude-tracker.rb
