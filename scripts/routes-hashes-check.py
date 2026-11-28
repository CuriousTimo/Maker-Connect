#!/usr/bin/env python3
"""The embedded styles and scripts hashed in crates/hub/tests/routes.txt match the files.

routes.txt's `# embedded` section holds `name sha256` for each embedded file; the full snapshot
(`access::tests::the_routes_are_as_checked_in`) needs Postgres and a long build, so a change to
one of these files is easy to commit without regenerating it. This checks the hashes alone, in
milliseconds: run from the pre-commit hook (`--staged`, what is being committed) and check.sh.
Fix: `MAKER_CONNECT_REGENERATE_ROUTES=1` with the routes test (see its doc comment).
ponytail: `header` (the page shell, built in Rust) is not checked here; the full test covers it.
Run with `python3 -I`. Standard library only."""
import hashlib
import subprocess
import sys

ROUTES = "crates/hub/tests/routes.txt"
STAGED = "--staged" in sys.argv


def read(path):
    if STAGED:
        return subprocess.run(["git", "show", f":{path}"], capture_output=True, check=True).stdout
    return open(path, "rb").read()


def main():
    root = subprocess.run(["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True,
                          check=True).stdout.strip()
    import os
    os.chdir(root)
    tracked = subprocess.run(["git", "ls-files", "crates/hub/src"], capture_output=True, text=True,
                             check=True).stdout.split()
    lines = read(ROUTES).decode().split("\n")
    embedded = lines[lines.index("# embedded") + 1:] if "# embedded" in lines else []
    bad = []
    for line in embedded:
        if not line.strip() or line.startswith("#"):
            break
        name, want = line.split()
        if name == "header":
            continue
        paths = [p for p in tracked if p.rsplit("/", 1)[-1] == name]
        if len(paths) != 1:
            bad.append(f"{name}: {len(paths)} files of that name under crates/hub/src")
            continue
        got = hashlib.sha256(read(paths[0])).hexdigest()
        if got != want:
            bad.append(f"{paths[0]}: changed, {ROUTES} still has its old hash")
    for b in bad:
        print("routes.txt:", b)
    if bad:
        print("regenerate: DATABASE_URL=… SQLX_OFFLINE=true MAKER_CONNECT_REGENERATE_ROUTES=1 cargo test -p "
              "maker-connect-hub --lib --features pg-tests,cameras the_routes_are_as_checked_in")
        return 1
    print("ok: routes.txt has the hash of every embedded style and script")
    return 0


if __name__ == "__main__":
    sys.exit(main())
