# Interceptly launch runbook: rename, push, redirect, tag

Everything here waits for the owner's go-ahead. The code, site, README and images are on the branch
`Ittipong/rename-to-interceptly-release`. Run the steps in this order from a clone of the repository.
Nothing below force-pushes or deletes a release or tag.

Variables used below:

```bash
BRANCH=Ittipong/rename-to-interceptly-release
OLD=Ittipong/mobile-debug-proxy
NEW=Ittipong/interceptly-mcp
TAG=v0.3.0-beta.1
```

## 0. Build the installers from the branch first (no release)

So far this branch was built, linted, tested and packaged on macOS only. CI runs only on pull
requests and on `main`, so Windows and Linux have not compiled it yet. Changes they will see first:
the Windows name in `crates/app/build.rs`, the new HTTPS client crates for the update check, and the
loop that renames the installers. A run by hand builds all three systems and makes no release.

```bash
gh workflow run installers.yml -R "$OLD" --ref "$BRANCH"
sleep 10
run=$(gh run list -R "$OLD" --workflow Installers --branch "$BRANCH" --limit 1 --json databaseId -q '.[0].databaseId')
gh run watch -R "$OLD" "$run" --exit-status
d=$(mktemp -d) && gh run download -R "$OLD" "$run" -D "$d" && find "$d" -type f | sort
# Expect exactly 6 files named Interceptly_0.3.0_<arch>.<ext> (no -beta.1: this run has no tag).
```

If it fails, fix it on the branch and run it again before step 3. Clippy and the tests run on
Windows and Linux for the first time when `main` is pushed (step 3); a failure there also stops
the release.

## 1. Rename the repository (before pushing main)

Renaming first means the new site never points at an address that does not exist yet.
GitHub redirects the old repository address (web, git, API, release downloads) to the new one.

```bash
gh repo rename interceptly-mcp -R "$OLD" --yes
git remote set-url origin "https://github.com/$NEW.git"   # every clone and worktree shares this
git fetch origin
```

**Never create a new repository called `mobile-debug-proxy` under this account.** GitHub's docs:
"If you create a new repository under your account in the future, do not reuse the original name of
the renamed repository. If you do, redirects to the renamed repository will no longer work."
That is why the old website is redirected from a different repository (step 4).

## 2. About, homepage and topics

```bash
gh repo edit "$NEW" \
  --description "Open-source Proxyman alternative with MCP. Your AI agent inspects & manipulates APIs. Zero clicks." \
  --homepage "https://ittipong.github.io/interceptly-mcp/"

# Replaces the whole topic list with these 10.
gh api -X PUT "repos/$NEW/topics" --input - <<'EOF'
{"names": ["proxyman-alternative", "mcp", "mcp-server", "model-context-protocol", "ai-agent",
           "claude-code", "debugging-proxy", "api-mocking", "https-proxy", "rust"]}
EOF
gh repo view "$NEW" --json description,homepageUrl,repositoryTopics
```

## 3. Fast-forward main and wait for CI and Pages

```bash
git fetch origin
git merge-base --is-ancestor origin/main "origin/$BRANCH" && echo "fast-forward OK"
git push origin "origin/${BRANCH}:refs/heads/main"    # refused unless it is a fast-forward (braces: zsh reads $BRANCH:r as a modifier)

gh run list -R "$NEW" --branch main --limit 3          # CI: macOS, Linux, Windows must pass
gh run watch -R "$NEW" "$(gh run list -R "$NEW" --branch main --workflow CI --limit 1 --json databaseId -q '.[0].databaseId')"
gh api "repos/$NEW/pages/builds/latest" -q .status      # wait for "built"
```

GitHub Pages keeps serving `main` `/docs`, now at https://ittipong.github.io/interceptly-mcp/.

## 4. Redirect the old website

After the rename, https://ittipong.github.io/mobile-debug-proxy/ stops working. The redirect pages
are in `site/redirect/` (rebuild with `python3 site/redirect.py`): one page per language with a meta
refresh, a canonical link and a script that keeps the `#section`, plus a `404.html` that sends any
other old path (`demo.mp4`, `og-image.png`, ...) to the same path on the new site.

They are published from the account's user site repository `Ittipong/ittipong.github.io`
(it does not exist yet). Its folder `mobile-debug-proxy/` then serves the old paths. This keeps the
repository redirect from step 1 working. It also makes https://ittipong.github.io/ itself show the
small "page not found, now Interceptly" page; other project sites (`/interceptly-mcp/`, ...) are
not affected.

```bash
gh repo create Ittipong/ittipong.github.io --public --description "Redirects for moved project sites"
tmp=$(mktemp -d)
cp -R site/redirect/. "$tmp"
git -C "$tmp" init -b main
git -C "$tmp" add -A
git -C "$tmp" commit -m "Redirect the old Mobile Debug Proxy site to Interceptly"
git -C "$tmp" remote add origin https://github.com/Ittipong/ittipong.github.io.git
git -C "$tmp" push -u origin main
# A user site usually publishes main on its own; if not:
gh api -X POST repos/Ittipong/ittipong.github.io/pages -f "source[branch]=main" -f "source[path]=/" || true
gh api repos/Ittipong/ittipong.github.io/pages/builds/latest -q .status   # wait for "built"
```

## 5. Tag the release

The installers workflow builds the six files, names them `Interceptly_0.3.0-beta.1_<arch>.<ext>`,
builds the app as version 0.3.0-beta.1 (the crate stays 0.3.0, which the .msi needs) and publishes a
pre-release titled "Interceptly v0.3.0-beta.1" with the notes in `notes/releases/v0.3.0-beta.1.md`.

```bash
git fetch origin
git tag -a "$TAG" -m "Interceptly $TAG" origin/main
git push origin "$TAG"
gh run watch -R "$NEW" "$(gh run list -R "$NEW" --workflow Installers --limit 1 --json databaseId -q '.[0].databaseId')"
# If the macOS job was cancelled because no runner was free:
#   gh run rerun <run id> -R "$NEW" --failed
```

## 6. Check what shipped

```bash
gh release view "$TAG" -R "$NEW" --json name,isPrerelease,assets -q '{name, isPrerelease, files: [.assets[].name]}'
# Expect 6 files: Interceptly_0.3.0-beta.1_aarch64.dmg, _x64.dmg, _x64-setup.exe, _x64_en-US.msi, _amd64.deb, _x86_64.AppImage

d=$(mktemp -d) && gh release download "$TAG" -R "$NEW" -p '*aarch64.dmg' -D "$d"
mnt=$(hdiutil attach -nobrowse -readonly "$d"/*.dmg | tail -1 | awk -F'\t' '{print $NF}')
codesign --verify --deep --strict --verbose=2 "$mnt/Interceptly.app"     # the .app inside, not the .dmg
/usr/libexec/PlistBuddy -c "Print CFBundleName" -c "Print CFBundleIdentifier" "$mnt/Interceptly.app/Contents/Info.plist"
hdiutil detach "$mnt"

# New site and share title
curl -s https://ittipong.github.io/interceptly-mcp/ | grep -o '<meta property="og:title"[^>]*>'
curl -s https://ittipong.github.io/interceptly-mcp/th/ | grep -o '<meta property="og:title"[^>]*>'
# Old site redirects (every language, and other files through 404.html)
for l in "" th/ zh-CN/ ja/ ko/ es/ pt-BR/ de/ fr/ vi/ id/; do
  curl -s "https://ittipong.github.io/mobile-debug-proxy/$l" | grep -o 'url=https://ittipong.github.io/interceptly-mcp/[^"]*'
done
curl -s -o /dev/null -w '%{http_code}\n' https://ittipong.github.io/mobile-debug-proxy/demo.mp4   # 404 page with the JS redirect
# Old repository address
curl -sI https://github.com/Ittipong/mobile-debug-proxy | grep -i '^location'
```

## 7. Left for the owner

- Upload `assets/social-preview.png` (1280×640) in the repository's Settings › General › Social preview.
- Rename the page on Buy Me a Coffee; register `interceptly.dev` and the @interceptly accounts if wanted;
  check the trademark.
- In your own Claude Code: `claude mcp remove mobile-debug-proxy` then
  `claude mcp add --transport http interceptly http://127.0.0.1:8900/mcp`.
- MCP Registry: the repository has no `server.json` yet, so there is nothing to rename. When listing it,
  use the name `io.github.ittipong/interceptly-mcp`.
