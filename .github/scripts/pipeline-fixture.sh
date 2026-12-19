#!/usr/bin/env bash
# Builds a throwaway content-pipeline fixture in DIR, for the driver's tests
# (crates/handforge-cli/tests/pipeline.rs) and for `fixture` dispatches of
# content-author.yml. No AI and no secrets are involved.
#
#   DIR/handforge             a handforge-like repository on `main`: the
#                             fixture track `systems` with `toy-kv` as its
#                             next planned challenge, pushed to DIR/origin.git
#   DIR/handforge-reference   the reference repository (empty `main`),
#                             pushed to DIR/reference.git
#   DIR/package               the authored toy-kv package the fake agent writes
#   DIR/reference-double      the fake agent's "reference": a harness test
#                             double (a one-line shell program), not a solution
#
# Usage: pipeline-fixture.sh DIR
# FIXTURE_HARNESS=<kind> gives the planned toy-kv a harness kind instead of
# `cli`; an unsupported kind (`udp`) blocks the plan at week 1.
set -euo pipefail

dir="${1:?usage: pipeline-fixture.sh DIR}"
src="${HF_SRC:-$(cd "$(dirname "$0")/../.." && pwd)}"
clean="$src/crates/handforge-content/tests/fixtures/clean-track"
mkdir -p "$dir"
dir="$(cd "$dir" && pwd)"

export GIT_AUTHOR_NAME=fixture GIT_AUTHOR_EMAIL=fixture@example.com
export GIT_COMMITTER_NAME=fixture GIT_COMMITTER_EMAIL=fixture@example.com

repo="$dir/handforge"
track="$repo/curriculum/systems"
mkdir -p "$track"
cp -R "$clean/." "$track/"
sed -i.bak 's/^id = "fixture"/id = "systems"/' "$track/track.toml" && rm "$track/track.toml.bak"
cat > "$repo/curriculum/pipeline.toml" <<'EOF'
track = "systems"
schedule_start = 2027-01-04
max_per_run = 1
max_attempts = 2
max_cost_usd = 5.0
EOF

# The authored package: runnable with `sh`, two core milestones.
pkg="$dir/package"
mkdir -p "$pkg"
cp -R "$track/challenges/toy-kv/." "$pkg/"
sed -i.bak -e 's|cargo build --release --quiet|true|' -e 's|target/release/{bin}|sh {src}/main.sh|' \
  "$pkg/challenge.toml" && rm "$pkg/challenge.toml.bak"
cat > "$pkg/checks/m1.toml" <<'EOF'
[[case]]
id = "echo"
explains = "Prints its first argument."
guide = "guide.md#milestone-1-store-and-fetch"
args = ["hello"]
expect.stdout = "hello\n"

[[case]]
id = "echo-two"
explains = "Prints another argument."
guide = "guide.md#milestone-1-store-and-fetch"
args = ["two"]
expect.stdout = "two\n"
EOF
cat > "$pkg/checks/m2.toml" <<'EOF'
[[case]]
id = "upper"
explains = "Upper-cases with --upper."
guide = "guide.md#milestone-2-go-faster"
args = ["--upper", "hi"]
expect.stdout = "HI\n"
EOF

# At the base, toy-kv is only its planned catalog entry.
rm -rf "$track/challenges/toy-kv"
mkdir -p "$track/challenges/toy-kv"
sed -e 's/^status = "ready"/status = "planned"/' -e "s/^harness = \[\"cli\"\]/harness = [\"${FIXTURE_HARNESS:-cli}\"]/" \
  "$pkg/challenge.toml" > "$track/challenges/toy-kv/challenge.toml"

# The reference test double, with the project files the dependency policy reads.
dbl="$dir/reference-double"
mkdir -p "$dbl/src"
cat > "$dbl/main.sh" <<'EOF'
#!/bin/sh
# HANDFORGE-REFERENCE: toy-kv (pipeline fixture test double)
if [ "$1" = --upper ]; then echo "$2" | tr a-z A-Z; exit 0; fi
echo "$1"
EOF
printf '# HANDFORGE-REFERENCE: toy-kv\n[package]\nname = "toy-kv"\nversion = "0.1.0"\nedition = "2024"\n' > "$dbl/Cargo.toml"
printf '// HANDFORGE-REFERENCE: toy-kv\nfn main() {}\n' > "$dbl/src/main.rs"

git init -q --bare -b main "$dir/origin.git"
git -C "$repo" init -q -b main
git -C "$repo" add -A
git -C "$repo" commit -q -m base
git -C "$repo" remote add origin "$dir/origin.git"
git -C "$repo" push -q origin main

ref="$dir/handforge-reference"
git init -q --bare -b main "$dir/reference.git"
mkdir -p "$ref"
git -C "$ref" init -q -b main
printf '# handforge-reference (fixture)\n' > "$ref/README.md"
git -C "$ref" add -A
git -C "$ref" commit -q -m base
git -C "$ref" remote add origin "$dir/reference.git"
git -C "$ref" push -q origin main

echo "fixture ready in $dir"
