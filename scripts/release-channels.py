#!/usr/bin/env python3
"""Generate/update packaging channel manifests from a GitHub release.

Reads the release assets (names, download URLs, SHA-256 digests) for
one tag of ciao22king/OpenWork and renders:

- winget:   packaging/winget/Ciao22king.OpenWork*.yaml (portable ow.exe)
- scoop:    packaging/scoop/openwork.json
- homebrew: packaging/homebrew/openwork.rb (formula for a tap)
- flatpak:  packaging/flatpak/io.github.ciao22king.OpenWork.yml archive
            pin (url + sha256 of the tag tarball) and the metainfo
            <release> entry, when --commit is given

Dry-run by default: prints a unified diff and writes nothing.
Pass --write to apply. No credentials are used and nothing is
submitted anywhere: winget-pkgs and homebrew-core/tap pull requests
stay a human step (see docs/release.md).

Asset digests come from the GitHub API `digest` field when present,
else from the release SHA256SUMS asset, else by downloading the
asset and hashing it locally (--download). A channel whose asset or
hash cannot be verified is skipped with a clear message instead of
inventing a hash.

Examples:
  scripts/release-channels.py --tag v0.0.5
  scripts/release-channels.py --tag v0.0.5 --write --commit <sha>
  scripts/release-channels.py --fixture release.json --tag v0.0.5
"""

import argparse
import difflib
import hashlib
import json
import os
import re
import sys
import urllib.request

REPO = "ciao22king/OpenWork"
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def fetch(url):
    request = urllib.request.Request(url, headers={"User-Agent": "OpenWork-Release-Channels"})
    with urllib.request.urlopen(request, timeout=60) as response:
        return response.read()


def load_release(tag, fixture):
    if fixture:
        with open(fixture, "r", encoding="utf-8") as handle:
            return json.load(handle)
    url = "https://api.github.com/repos/%s/releases/tags/%s" % (REPO, tag)
    return json.loads(fetch(url).decode("utf-8"))


def asset_map(release, download):
    assets = {}
    sums = {}
    for asset in release.get("assets", []):
        name = asset.get("name", "")
        if name in ("SHA256SUMS", "SHA256SUMS.txt") and asset.get("browser_download_url"):
            try:
                text = fetch(asset["browser_download_url"]).decode("utf-8", "replace")
                for line in text.splitlines():
                    fields = line.split()
                    if len(fields) >= 2:
                        sums[fields[1].lstrip("*")] = fields[0].lower()
            except Exception as error:  # noqa: BLE001 - reported, channel skipped
                print("warning: could not read %s: %s" % (name, error), file=sys.stderr)
    for asset in release.get("assets", []):
        name = asset.get("name", "")
        digest = (asset.get("digest") or "").removeprefix("sha256:").lower()
        if len(digest) != 64:
            digest = sums.get(name, "")
        if len(digest) != 64 and download and asset.get("browser_download_url"):
            digest = hashlib.sha256(fetch(asset["browser_download_url"])).hexdigest()
        assets[name] = {
            "url": asset.get("browser_download_url", ""),
            "sha256": digest if len(digest) == 64 else "",
        }
    return assets


def read(path):
    try:
        with open(os.path.join(ROOT, path), "r", encoding="utf-8") as handle:
            return handle.read()
    except FileNotFoundError:
        return ""


def render_winget(version, asset):
    installer = """PackageIdentifier: Ciao22king.OpenWork
PackageVersion: {version}
InstallerLocale: en-US
InstallerType: portable
Installers:
  - Architecture: x64
    InstallerType: portable
    InstallerUrl: {url}
    InstallerSha256: {sha}
    Commands:
      - ow
ManifestType: installer
ManifestVersion: 1.6.0
""".format(version=version, url=asset["url"], sha=asset["sha256"].upper())
    locale = """PackageIdentifier: Ciao22king.OpenWork
PackageVersion: {version}
PackageLocale: en-US
Publisher: Ciao22king
PackageName: OpenWork
License: Apache-2.0
ShortDescription: Cross-platform .ow app runner
Moniker: ow
Tags:
  - console
  - framework
  - runner
  - interpreter
ManifestType: defaultLocale
ManifestVersion: 1.6.0
""".format(version=version)
    version_file = """PackageIdentifier: Ciao22king.OpenWork
PackageVersion: {version}
DefaultLocale: en-US
ManifestType: version
ManifestVersion: 1.6.0
""".format(version=version)
    return {
        "packaging/winget/Ciao22king.OpenWork.installer.yaml": installer,
        "packaging/winget/Ciao22king.OpenWork.locale.en-US.yaml": locale,
        "packaging/winget/Ciao22king.OpenWork.yaml": version_file,
    }


def render_scoop(version, asset):
    data = {
        "version": version,
        "description": "Cross-platform .ow app runner",
        "homepage": "https://github.com/ciao22king/OpenWork",
        "license": "Apache-2.0",
        "architecture": {
            "64bit": {"url": asset["url"], "hash": asset["sha256"]}
        },
        "bin": [["ow-windows-x64.exe", "ow"]],
    }
    return {"packaging/scoop/openwork.json": json.dumps(data, indent=2) + "\n"}


def render_homebrew(version, mac_arm, mac_x64, linux):
    def block(asset, indent="    "):
        return '%surl "%s"\n%ssha256 "%s"\n' % (indent, asset["url"], indent, asset["sha256"])

    formula = '''class Openwork < Formula
  desc "Cross-platform .ow app runner"
  homepage "https://github.com/ciao22king/OpenWork"
  version "{version}"
  license "Apache-2.0"

  on_macos do
    on_arm do
{mac_arm}    end
    on_intel do
{mac_x64}    end
  end

  on_linux do
    on_intel do
{linux}    end
  end

  def install
    binary = Dir["ow-*"].first
    bin.install binary => "ow"
  end

  test do
    assert_match "ow {version}", shell_output("#{{bin}}/ow --version")
  end
end
'''.format(
        version=version,
        mac_arm=block(mac_arm, "      "),
        mac_x64=block(mac_x64, "      "),
        linux=block(linux, "      "),
    )
    return {"packaging/homebrew/openwork.rb": formula}


def render_flatpak(commit, tarball_sha, version, date):
    path = "packaging/flatpak/io.github.ciao22king.OpenWork.yml"
    text = read(path)
    if not text:
        return {}
    url = "https://github.com/%s/archive/%s.tar.gz" % (REPO, commit)
    text = re.sub(
        r"url: https://github\.com/ciao22king/OpenWork/archive/[0-9a-f]+\.tar\.gz",
        "url: " + url,
        text,
    )
    text = re.sub(r"(?m)^(\s+sha256: )[0-9a-f]{64}$", r"\g<1>" + tarball_sha, text, count=1)
    text = re.sub(
        r"# Tarball of commit [0-9a-f]+ on main\.",
        "# Tarball of commit %s on main." % commit,
        text,
    )
    out = {path: text}
    meta_path = "packaging/flatpak/io.github.ciao22king.OpenWork.metainfo.xml"
    meta = read(meta_path)
    if meta and ('version="%s"' % version) not in meta and date:
        entry = (
            '    <release version="%s" date="%s">\n'
            "      <description>\n"
            "        <p>OpenWork %s. See the GitHub release notes for details.</p>\n"
            "      </description>\n"
            "    </release>\n" % (version, date, version)
        )
        meta = meta.replace("  <releases>\n", "  <releases>\n" + entry, 1)
        out[meta_path] = meta
    return out


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--tag", required=True, help="release tag, e.g. v0.0.5")
    parser.add_argument("--write", action="store_true", help="apply changes (default: dry-run diff)")
    parser.add_argument("--commit", default="", help="commit the tag points at (Flatpak pin)")
    parser.add_argument("--date", default="", help="release date YYYY-MM-DD (metainfo entry)")
    parser.add_argument("--download", action="store_true",
                        help="download assets to hash them when no digest/SHA256SUMS exists")
    parser.add_argument("--fixture", default="", help="read release JSON from this file (tests)")
    args = parser.parse_args()

    version = args.tag.lstrip("v")
    if not re.fullmatch(r"\d+\.\d+\.\d+([-.+][0-9A-Za-z.-]+)?", version):
        print("error: --tag must look like v1.2.3", file=sys.stderr)
        return 2
    try:
        release = load_release(args.tag, args.fixture)
    except Exception as error:  # noqa: BLE001
        print("error: could not load release %s: %s" % (args.tag, error), file=sys.stderr)
        print("The release must exist on GitHub first; nothing was changed.", file=sys.stderr)
        return 1
    assets = asset_map(release, args.download)

    planned = {}
    skipped = []

    def need(name):
        asset = assets.get(name)
        if not asset or not asset["url"]:
            skipped.append("%s: asset missing from release %s" % (name, args.tag))
            return None
        if not asset["sha256"]:
            skipped.append(
                "%s: no verifiable sha256 (no API digest, no SHA256SUMS; "
                "rerun with --download)" % name
            )
            return None
        return asset

    windows = need("ow-windows-x64.exe")
    if windows:
        planned.update(render_winget(version, windows))
        planned.update(render_scoop(version, windows))
    mac_arm = need("ow-macos-arm64")
    mac_x64 = need("ow-macos-x64")
    linux = need("ow-linux-x64")
    if mac_arm and mac_x64 and linux:
        planned.update(render_homebrew(version, mac_arm, mac_x64, linux))
    if args.commit:
        tarball = "https://github.com/%s/archive/%s.tar.gz" % (REPO, args.commit)
        try:
            tarball_sha = hashlib.sha256(fetch(tarball)).hexdigest()
            planned.update(render_flatpak(args.commit, tarball_sha, version, args.date))
        except Exception as error:  # noqa: BLE001
            skipped.append("flatpak: could not fetch %s: %s" % (tarball, error))
    else:
        skipped.append("flatpak: pass --commit <sha> to update the archive pin")

    changed = 0
    for path in sorted(planned):
        old = read(path)
        new = planned[path]
        if old == new:
            print("unchanged: %s" % path)
            continue
        changed += 1
        diff = difflib.unified_diff(
            old.splitlines(keepends=True),
            new.splitlines(keepends=True),
            fromfile="a/" + path,
            tofile="b/" + path,
        )
        sys.stdout.writelines(diff)
        if args.write:
            full = os.path.join(ROOT, path)
            os.makedirs(os.path.dirname(full), exist_ok=True)
            with open(full, "w", encoding="utf-8") as handle:
                handle.write(new)
            print("wrote: %s" % path)
    for note in skipped:
        print("skipped: %s" % note, file=sys.stderr)
    if not args.write and changed:
        print("dry-run: %d file(s) would change; rerun with --write to apply" % changed)
    return 0


if __name__ == "__main__":
    sys.exit(main())
