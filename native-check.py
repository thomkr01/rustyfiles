"""Runner-only entry points. Never ship unattended removal in a product binary."""
from pathlib import Path
import os, sys, subprocess, shutil, tempfile

if os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("GITHUB_REPOSITORY") != "thomkr01/rustyfiles":
    sys.exit("Disposable Actions runner required")
mode = sys.argv[1]
def run(*args, **kw):
    print("+", *args, flush=True)
    subprocess.run(args, check=True, timeout=150, **kw)

if mode == "linux":
    path = Path("crates/rf-app/src/main.rs")
    path.write_text(path.read_text().replace("fn main() {", '''fn main() {
    if std::env::var("RF_CI_DISPOSABLE").as_deref() == Ok("yes") {
        let action = std::env::args().nth(1).unwrap();
        assert!(matches!(action.as_str(), "repair" | "keep" | "purge"));
        rf_linux::maintenance::run(action != "repair", action == "purge").unwrap();
        return;
    }
'''))
elif mode == "mac":
    src = Path("macos/Sources/RustyFiles")
    path = src / "AppDelegate.swift"
    needle = "func applicationDidFinishLaunching(_ notification: Notification) {"
    path.write_text(path.read_text().replace(needle, needle + '''
        if ProcessInfo.processInfo.environment["RF_CI_DISPOSABLE"] == "yes" {
            MacMaintenance.ask()
            return
        }
'''))
    path = src / "MacMaintenance.swift"
    s = path.read_text()
    s = s[:s.index("        let alert = NSAlert()")] + r'''
        let remove = true
        let purge = CommandLine.arguments.last == "purge"
        precondition(["keep", "purge"].contains(CommandLine.arguments.last ?? ""))
        print("Runner invoking actual maintenance, purge: \(purge)")
''' + s[s.index("        busy = true"):]
    s = s[:s.index("        let alert = NSAlert()")] + r'''
        print("Maintenance failed: \(detail)")
        exit(2)
    }

''' + s[s.index("    private static func restore()"):]
    path.write_text(s)
elif mode == "check-image":
    original, = Path("target/linux-appimage").glob("*.AppImage")
    for choice in ("keep","purge"):
        home = Path(tempfile.mkdtemp())
        profile = home / ".config/rustyfiles"
        profile.mkdir(parents=True)
        image = home / "rustyfiles.AppImage"
        shutil.copy2(original, image)
        (profile/"settings.toml").write_text("# sentinel")
        (profile/"mine.txt").touch()
        env = dict(os.environ, APPIMAGE_EXTRACT_AND_RUN="1", RF_CI_DISPOSABLE="yes", HOME=str(home),
                   XDG_CONFIG_HOME=str(home/".config"), XDG_DATA_HOME=str(home/".local/share"), XDG_CACHE_HOME=str(home/".cache"))
        run(image,choice,env=env)
        assert not image.exists() and (profile/"mine.txt").exists()
        assert (profile/"settings.toml").exists() == (choice == "keep")
        print("PASS AppImage", choice)
elif mode in ("check-linux","check-rpm"):
    deb, = Path("target/linux-deb").glob("*.deb")
    assert not Path("/usr/bin/rustyfiles").exists()
    for choice in ("keep", "purge"):
        home = Path(tempfile.mkdtemp())
        profile = home / ".config/rustyfiles"
        profile.mkdir(parents=True)
        prefs = profile / "settings.toml"
        prefs.write_text("# sentinel")
        (profile/"mine.txt").write_text("personal")
        (profile/"rustyfiles.log").touch()
        auto = home / ".config/autostart/com.rustyfiles.linux.desktop"
        auto.parent.mkdir()
        mime = home / ".config/mimeapps.list"
        env = ["sudo", "env", f"HOME={home}", f"XDG_CONFIG_HOME={home}/.config",
               f"XDG_DATA_HOME={home}/.local/share", f"XDG_CACHE_HOME={home}/.cache",
               "RF_CI_DISPOSABLE=yes", "/usr/bin/rustyfiles"]
        if mode == "check-rpm":
            package, = Path("target/linux-rpm/rpmbuild/RPMS").glob("*/*.rpm")
            # The equivalent shared libraries are installed via apt in the preceding job step.
            run("sudo","rpm","--nodeps","-i",package)
            env[2] = "HOME=/root"
        else:
            run("sudo", "apt-get", "install", "--no-install-recommends", "-y", str(deb.resolve()))
        for action in ("repair", choice):
            auto.write_text("[Desktop Entry]\nName=rustyfiles\nIcon=rustyfiles\nExec=/usr/bin/rustyfiles\n")
            mime.write_text("[Default Applications]\ninode/directory=rustyfiles.desktop;other.desktop;\ntext/plain=test.desktop;\n")
            run(*env, action)
            assert not auto.exists()
            assert "rustyfiles.desktop" not in mime.read_text()
            assert "other.desktop" in mime.read_text() and "text/plain=test.desktop" in mime.read_text()
            assert (profile/"mine.txt").read_text() == "personal"
            assert prefs.exists() == (action != "purge")
            assert Path("/usr/bin/rustyfiles").exists() == (action == "repair")
        assert not (profile/"rustyfiles.log").exists()
        assert not Path("/usr/share/applications/rustyfiles.desktop").exists()
        status = subprocess.run(["dpkg-query","-W","-f=" + "$" + "{db:Status-Status}","rustyfiles"],capture_output=True,text=True)
        assert status.stdout.strip() != "installed"
        if mode == "check-rpm":
            assert subprocess.run(["sudo","rpm","-q","rustyfiles"]).returncode != 0
        print(f"PASS {mode} repair and {choice}", flush=True)
elif mode in ("check-mac","check-brew"):
    home = Path.home()
    profile = home / "Library/Application Support/rustyfiles"
    profile.mkdir(parents=True, exist_ok=True)
    app = home / "Applications/rustyfiles.app"
    app.parent.mkdir(exist_ok=True)
    assert not app.exists()
    for choice in ("keep","purge"):
        if mode == "check-brew":
            run("brew","install","--cask","--appdir="+str(app.parent),"rfchecks/local/rustyfiles")
            cask = Path(subprocess.check_output(["brew", "--caskroom"],text=True).strip()) / "rustyfiles"
            receipt = cask / ".metadata/INSTALL_RECEIPT.json"
            assert receipt.is_file(), receipt
            def installed():
                names = subprocess.check_output(["brew", "list", "--cask", "-1"],text=True).splitlines()
                return any(name.split("/")[-1] == "rustyfiles" for name in names)
            assert installed(), "cask missing before removal"
        else:
            run("ditto", "macos/build/rustyfiles.app", app)
        run("codesign","--verify","--deep",app)
        run("defaults","write","com.rustyfiles.mac","rfTrial","-string","sentinel")
        run("defaults","write","-g","NSFileViewer","-string","com.rustyfiles.mac")
        (profile/"bookmarks.json").write_text("[]")
        (profile/"mine.txt").write_text("personal")
        (profile/"folder_sizes.json").write_text("{}")
        run(app / "Contents/MacOS/RustyFiles",choice,env=dict(os.environ, RF_CI_DISPOSABLE="yes",RF_NOFERRY="1"))
        assert not app.exists(), "app still installed"
        assert not (profile/"folder_sizes.json").exists()
        assert (profile/"bookmarks.json").exists() == (choice == "keep")
        assert (profile/"mine.txt").read_text() == "personal"
        prefs = subprocess.run(["defaults","read","com.rustyfiles.mac","rfTrial"],capture_output=True,text=True)
        assert ("sentinel" in prefs.stdout) == (choice == "keep")
        viewer = subprocess.run(["defaults","read","-g","NSFileViewer"],capture_output=True,text=True)
        assert "com.rustyfiles.mac" not in viewer.stdout
        if mode == "check-brew":
            assert not receipt.exists(), "Homebrew receipt left behind"
            assert not installed(), "Homebrew still lists rustyfiles"
            assert not (cask / "1.3.4").exists(), "cask version left behind"
            print("Verified Homebrew receipt, version and listing removed", flush=True)
        print(f"PASS {mode} bundle and profile {choice}",flush=True)
else:
    sys.exit("Unknown job")
