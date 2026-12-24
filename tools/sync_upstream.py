"""Sync upstream branches without checking out or executing upstream code.

Clean merges retain both histories. Conflicting branches are left unchanged.
No tags, releases, branch deletions, force pushes or conflict-side overrides.
"""
import argparse
import json
import os
from pathlib import Path
import subprocess

UPSTREAM = "https://github.com/MuRongxin/CLANNAD-remake.git"


def git(root, *args, check=True, input=None):
    return subprocess.run(
        ["git", *args], cwd=root, input=input, text=True, encoding="utf-8",
        stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=check,
    )


def refs(root, remote):
    rows = git(root, "for-each-ref", "--format=%(refname:strip=3) %(objectname)",
               f"refs/remotes/{remote}/").stdout.splitlines()
    return dict(row.split(" ", 1) for row in rows if not row.startswith("HEAD "))


def ancestor(root, old, new):
    result = git(root, "merge-base", "--is-ancestor", old, new, check=False)
    if result.returncode not in (0, 1):
        raise RuntimeError(result.stderr.strip())
    return result.returncode == 0


def sync(root, upstream=UPSTREAM, origin="origin", *, publish=False):
    root = Path(root)
    # A partial fetch avoids downloading historical artwork for unchanged refs.
    for source, remote in ((upstream, "upstream"), (origin, "origin")):
        git(root, "fetch", "--no-tags", "--prune", "--filter=blob:none", source,
            f"+refs/heads/*:refs/remotes/{remote}/*")
    source_refs, fork_refs = refs(root, "upstream"), refs(root, "origin")
    result = []
    for branch, upstream_sha in sorted(source_refs.items()):
        old = fork_refs.get(branch)
        row = {"branch": branch, "upstream": upstream_sha, "before": old}
        try:
            if old and ancestor(root, upstream_sha, old):
                row["status"] = "current"
                result.append(row)
                continue
            candidate = upstream_sha
            status = "created" if old is None else "fast-forward"
            if old and not ancestor(root, old, upstream_sha):
                merge = git(root, "merge-tree", "--write-tree", old, upstream_sha, check=False)
                if merge.returncode == 1:
                    row.update(status="conflict", details=merge.stdout)
                    result.append(row)
                    continue
                if merge.returncode:
                    raise RuntimeError(merge.stderr.strip())
                tree = merge.stdout.splitlines()[0]
                candidate = git(root, "commit-tree", tree, "-p", old, "-p", upstream_sha,
                                input=f"Merge official upstream {branch}\n").stdout.strip()
                status = "merged"
            row.update(status=status, after=candidate, published=False)
            if publish:
                # The old fork tip is always an ancestor. A concurrent push is
                # rejected by Git rather than overwriting the newer branch.
                git(root, "push", origin, f"{candidate}:refs/heads/{branch}")
                row["published"] = True
        except (subprocess.CalledProcessError, RuntimeError) as error:
            row.update(status="error", details=getattr(error, "stderr", None) or str(error))
        result.append(row)
    return result


def dispatch_checks(root, rows, repository):
    for row in rows:
        if not row.get("published"):
            continue
        workflow = ".github/workflows/accessibility.yml"
        if git(root, "cat-file", "-e", f"{row['after']}:{workflow}", check=False).returncode:
            continue  # Data-only/new upstream branches may have no game workflow.
        request = subprocess.run(
            ["gh", "api", "--method", "POST",
             f"repos/{repository}/actions/workflows/accessibility.yml/dispatches", "--input", "-"],
            input=json.dumps({"ref": row["branch"]}), text=True,
            stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        )
        row["checks"] = "dispatched" if request.returncode == 0 else "dispatch-failed"
        if request.returncode:
            row["check_error"] = request.stderr.strip()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--upstream", default=UPSTREAM)
    parser.add_argument("--origin", default="origin")
    parser.add_argument("--publish", action="store_true", help="push clean candidates; default is a preview")
    parser.add_argument("--dispatch-checks", action="store_true")
    parser.add_argument("--repository", default=os.environ.get("GITHUB_REPOSITORY"))
    parser.add_argument("--report", type=Path, default=Path("upstream-sync-report.json"))
    args = parser.parse_args()
    if args.dispatch_checks and not args.repository:
        parser.error("--dispatch-checks requires --repository or GITHUB_REPOSITORY")
    root = Path(__file__).resolve().parents[1]
    rows = sync(root, args.upstream, args.origin, publish=args.publish)
    if args.dispatch_checks and args.publish:
        dispatch_checks(root, rows, args.repository)
    args.report.parent.mkdir(parents=True, exist_ok=True)
    args.report.write_text(json.dumps(rows, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    summary = ["| Branch | Result | Checks |", "| --- | --- | --- |"]
    for row in rows:
        branch = row['branch'].replace("|", "&#124;")
        summary.append(f"| `{branch}` | {row['status']} | {row.get('checks', '')} |")
    print("\n".join(summary))
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as output:
            output.write("\n".join(summary) + "\n\nSee the JSON artifact for conflict paths and errors.\n")
    return int(any(row["status"] in ("conflict", "error") or
                   row.get("checks") == "dispatch-failed" for row in rows))


if __name__ == "__main__":
    raise SystemExit(main())
