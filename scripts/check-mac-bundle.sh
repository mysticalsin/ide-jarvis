#!/usr/bin/env bash
# Check the installable Mac bundle contract. This does not build a .app or .dmg.
set -euo pipefail
cd "$(dirname "$0")/.."

python3 - <<'PY'
import json
import pathlib
import sys

root = pathlib.Path(".").resolve()
conf_path = root / "apps/desktop/src-tauri/tauri.conf.json"
conf = json.loads(conf_path.read_text())
bundle = conf["bundle"]
macos = bundle["macOS"]
errors = []

def check(ok, message):
    if not ok:
        errors.append(message)

check(bundle.get("active") is True, "bundle.active is not true")
targets = bundle.get("targets") or []
check("app" in targets and "dmg" in targets, f"Mac app and dmg targets missing from {targets}")
check("deb" in targets, f"linux deb target missing from {targets}")
check(conf.get("productName") == "Jarvis", "productName is not Jarvis")
check(conf.get("identifier") == "computer.jarvis.desktop", "identifier changed")
check(bundle.get("category") == "DeveloperTool", "category is not DeveloperTool")
check(macos.get("minimumSystemVersion") == "12.0", "minimumSystemVersion is not 12.0")
check(macos.get("signingIdentity") is None, "signingIdentity is set; that would claim a signature")
check(macos.get("providerShortName") is None, "providerShortName is set; that would claim notarization")
check(macos.get("hardenedRuntime") is True, "hardenedRuntime is not true")
check(macos.get("infoPlist") == "Info.plist", "infoPlist is not a plist path")
plist = (root / "apps/desktop/src-tauri/Info.plist").read_text()
check("CFBundleDisplayName" in plist and "<string>Jarvis</string>" in plist, "display name is not Jarvis")
check("public.app-category.developer-tools" in plist, "Info.plist category")
check("NSHighResolutionCapable" in plist, "Info.plist is not high resolution")
dmg = macos.get("dmg") or {}
check(dmg.get("appPosition", {}).get("x") == 180, "dmg app position")
check(dmg.get("applicationFolderPosition", {}).get("x") == 480, "dmg Applications position")
check(
    dmg.get("applicationFolderPosition", {}).get("x", 0) > dmg.get("appPosition", {}).get("x", 0),
    "Applications folder is not to the right of the app",
)
command = conf["build"].get("beforeBuildCommand") or ""
check("build-desktop-frontend.sh" in command, "beforeBuildCommand does not build the desktop frontend")
script = (root / "apps/desktop/src-tauri/build-web.sh").read_text()
check("pnpm --dir apps/web build" in script, "build-web.sh does not build apps/web")
frontend = (root / "scripts/build-desktop-frontend.sh").read_text()
check("JARVIS_DESKTOP_BUNDLE" in frontend, "desktop frontend hook is missing")
entitlements = (root / "apps/desktop/src-tauri/entitlements.plist").read_text()
check("com.apple.security.network.client" in entitlements, "missing network client entitlement")
check("com.apple.security.app-sandbox" not in entitlements, "app sandbox is claimed")
lib = (root / "apps/desktop/src-tauri/src/lib.rs").read_text()
check('TitleBarStyle::Overlay' in lib, "macOS title bar is not an overlay")
check('target_os = "macos"' in lib, "overlay is not limited to macOS")
branding = (root / "scripts/check-no-t3-branding.sh").read_text()
pattern_line = next(line for line in branding.splitlines() if line.startswith("pattern="))
raw = pattern_line[len("pattern="):]
if not raw.startswith("'"):
    errors.append("branding pattern is not single quoted")
else:
    parsed = []
    i = 1
    while i < len(raw):
        if raw[i] == "'":
            if raw[i:i + 5] == "'\"'\"'":
                parsed.append("'")
                i += 5
                continue
            break
        parsed.append(raw[i])
        i += 1
    blob = conf_path.read_text() + entitlements + lib + plist
    for item in "".join(parsed).split("|"):
        if item and item in blob:
            errors.append("upstream editor brand in the desktop bundle")
            break
for icon in bundle["icon"]:
    path = root / "apps/desktop/src-tauri" / icon
    data = path.read_bytes()
    check(len(data) > 32, f"icon too small: {icon}")
png = (root / "apps/desktop/src-tauri/icons/icon.png").read_bytes()
icns = (root / "apps/desktop/src-tauri/icons/icon.icns").read_bytes()
check(png.startswith(b"\x89PNG"), "icon.png is not a png")
check(icns.startswith(b"icns"), "icon.icns is not an icns")
if errors:
    print("\n".join(errors), file=sys.stderr)
    sys.exit(1)
print("Mac bundle contract: app and dmg targets, Jarvis name, unsigned.")
PY
