//! Discussion 5118. Installed apps > Modify and About start this same short-lived process.
//! It must work before the single instance check, even with a broken file picker.
use crate::t;
use rf_win::single_instance::{confirm_maintenance, notice};
use std::path::{Path, PathBuf};
use std::process::Command;

pub const ARG: &str = "--rustyfiles-maintenance";
const PURGE: &str = "RUSTYFILES_UNINSTALL_PROFILE";
const ENTRY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\rustyfiles";

fn updater(exe: &Path) -> Option<PathBuf> {
    let current = exe.parent()?;
    if !current.file_name()?.eq_ignore_ascii_case("current") || !exe.file_name()?.eq_ignore_ascii_case("rustyfiles.exe") {
        return None;
    }
    Some(current.parent()?.join("Update.exe"))
}

fn installed(exe: &Path) -> Option<PathBuf> {
    let update = updater(exe)?;
    let app = super::manager()?;
    (update.is_file() && !update.with_file_name(".msi-installed").exists()
        && app.get_app_id() == "rustyfiles" && !app.get_is_portable()
        && rf_win::portable::data_dir().is_none()).then_some(update)
}

fn isolated() -> bool {
    std::env::var_os("RUSTYFILES_CONFIG_DIR").is_some() || rf_win::package::is_packaged()
}

pub fn register() {
    if isolated() { return; }
    let Ok(exe) = std::env::current_exe() else { return };
    let Some(update) = installed(&exe) else { return };
    register_for(ENTRY, &exe, &update);
}

fn register_for(entry: &str, exe: &Path, update: &Path) {
    let Ok(key) = windows_registry::CURRENT_USER.options().read().write().open(entry) else { return };
    // #3865: antivirus may remove current\rustyfiles.exe. Uninstall must still start Update.exe.
    let original = format!("\"{}\" --uninstall", update.display());
    if !key.get_string("UninstallString").is_ok_and(|s| s.eq_ignore_ascii_case(&original)) { return; }
    let command = format!("\"{}\" {ARG}", exe.display());
    if let Err(e) = key.set_string("ModifyPath", &command).and_then(|_| key.set_u32("NoModify", 0)) {
        log::warn!("Installed apps > Modify: {e}");
    }
}

pub fn launch() {
    if let Err(e) = std::env::current_exe().and_then(|exe| Command::new(exe).arg(ARG).spawn()) {
        notice(t!("rustyfiles'ı kaldır"), &e.to_string());
    }
}

pub fn run() {
    if isolated() {
        notice(t!("rustyfiles'ı kaldır"), t!("Özel ayar klasörü veya Store sürümü kullanılırken bu işlem yapılamaz."));
        return;
    }
    rf_i18n::set(crate::settings::Settings::load_raw().language);
    let title = t!("rustyfiles'ı kaldır");
    let update = std::env::current_exe().ok().and_then(|exe| installed(&exe));
    let uninstall = if update.is_some() {
        let Some(answer) = confirm_maintenance(title, t!("Evet: rustyfiles'ı kaldır.\nHayır: Yalnızca Windows ayarlarını geri yükle.\nİptal: Hiçbir şeyi değiştirme.")) else { return };
        answer
    } else {
        if confirm_maintenance(title, t!("Taşınabilir kopyayı klasörünü silerek, Scoop sürümünü scoop uninstall rustyfiles ile kaldırabilirsiniz. Önce klasörleri, Aç / Kaydet pencerelerini ve başlangıç ayarlarını geri yüklemek ister misiniz?")) != Some(true) { return; }
        false
    };
    let mut purge = false;
    if uninstall {
        let Some(keep) = confirm_maintenance(title, t!("Yeniden kurulum için ayarlar, temalar ve hyperdrive hesapları saklansın mı?\nEvet: Sakla ve kaldır.\nHayır: Ayarları da sil.\nİptal: Vazgeç.")) else { return };
        purge = !keep;
        if purge && confirm_maintenance(title, t!("rustyfiles ile birlikte ayarlar, temalar, geçmiş, kayıtlı hyperdrive hesapları ve iş günlükleri kalıcı olarak silinsin mi? Kişisel belgeler, tanınmayan dosyalar ve hâlâ gereken kurtarma kayıtları korunur.")) != Some(true) { return; }
    }
    rf_win::shell::ensure_com();
    if uninstall && !crate::admin_helper::remove_for_uninstall() {
        notice(title, t!("Yardımcı kaldırılamadı. Kaldırma işlemi durduruldu."));
        return;
    }
    if let Err(e) = super::restore_windows() {
        notice(title, &format!("{}\n{e:#}", t!("Windows ayarları geri yüklenemedi. Yeniden deneyin.")));
        return;
    }
    if let Some(update) = update.filter(|_| uninstall) {
        // Velopack closes the running copy and starts the uninstall hook. Do not leave a marker
        // on disk that could turn a later, unrelated uninstall into a purge.
        if let Err(e) = Command::new(update).arg("--uninstall").env(PURGE, if purge { "remove" } else { "keep" }).spawn() {
            notice(title, &e.to_string());
        }
    } else {
        notice(title, t!("Windows ayarları geri yüklendi. Açık uygulamaları yeniden başlatın."));
    }
}

pub(super) fn clean_profile() {
    if isolated() || rf_win::portable::data_dir().is_some() { return; }
    let purge = std::env::var(PURGE).as_deref() == Ok("remove");
    for base in [dirs::data_dir(), dirs::data_local_dir()].into_iter().flatten() {
        let root = base.join("rustyfiles");
        if let Err(e) = clean(&root, purge) {
            log::warn!("uninstall: {}: {e}", root.display());
        }
    }
}

// Only named profile data is ours. Explorer recovery notes belong to the restore routines:
// if Explorer was still unavailable, the next repair must be able to read them.
const PROFILE_DIRS: &[&str] = &[
    "themes", "icon-themes", "rclone", "ferry", "wallpapers", "dock-pins", "jobs",
    "index", "thumbcache", "hyperdownload", "addons",
];
const PROFILE_FILES: &[&str] = &[
    "settings.toml", "directlook.toml", "desktop-colour.txt", "desktop-layout.json",
    "arrivals.json", "folder-columns.json", "folder-defaults.json", "folded-groups.json",
    "quicksearch-picks.json", "shell-state.json", "tags.json", "bookmarks.json", "layouts.json",
    "organizer.json", "hyperdownload-history.json", "open-save-off", "log-filter.txt",
    "dock-pins.json", "dock-recents.json", "start-pins.json", "tray-order.json", "apps.json",
    "clipboard-pins.dat", "emoji.json", "folder_history.json", "windows-after-restart.json", "calendar.ics",
];
const TRANSIENT: &[&str] = &[
    "rustyfiles.log", "rustyfiles.log.old", "crash.log", "shell-guard.log", "shell-guard.log.old",
    "settings-catalogue.tsv", "quicksearch.json", "preview-trace.log", "dialog.log", "foldersizes.bin",
    "network-last.txt", "gpu-device-ms", "waves.bin", "shell-startup.log", "shell-timing.log",
    "dialog-windows-apps.txt", "dock-parts.txt", "recycle-bins.tsv",
];

fn preference(name: &str) -> bool {
    let hashed = |prefix: &str, suffix: &str, len: usize| {
        name.strip_prefix(prefix).and_then(|s| s.strip_suffix(suffix))
            .is_some_and(|s| s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit()))
    };
    PROFILE_FILES.contains(&name) || name.starts_with("settings.toml.bak-")
        || name.strip_suffix(".broken").is_some_and(|s| PROFILE_FILES.contains(&s))
        || hashed("calendar-", ".ics", 16) || hashed("desktop-layout-scratch-", ".json", 8)
}

fn clean(root: &Path, purge: bool) -> std::io::Result<()> {
    use std::os::windows::fs::MetadataExt;
    // Never follow a junction, and never recurse into unknown files in a shared profile.
    if !root.try_exists()? { return Ok(()); }
    if root.symlink_metadata()?.file_attributes() & 0x400 != 0 {
        return Err(std::io::Error::other("profile is a reparse point"));
    }
    let mut error = None;
    for entry in std::fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let meta = entry.metadata()?;
        if meta.file_attributes() & 0x400 != 0 { continue; }
        let result = if meta.is_dir() && purge && PROFILE_DIRS.contains(&name) {
            std::fs::remove_dir_all(entry.path())
        } else if meta.is_file() && (TRANSIENT.contains(&name) || purge && preference(name)) {
            std::fs::remove_file(entry.path())
        } else {
            continue;
        };
        if let Err(e) = result { error = Some(e); }
    }
    if purge { let _ = std::fs::remove_dir(root); }
    error.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modify_opens_maintenance_without_replacing_velopack_or_other_installs() {
        use windows_registry::CURRENT_USER;
        let entry = format!(r"Software\rf-maintenance-{}", std::process::id());
        let key = CURRENT_USER.create(&entry).unwrap();
        let exe = Path::new(r"C:\Custom Folder\current\rustyfiles.exe");
        let update = updater(exe).unwrap();
        key.set_u32("NoModify", 1).unwrap();
        key.set_string("UninstallString", "other.exe").unwrap();
        key.set_string("QuietUninstallString", "silent").unwrap();
        register_for(&entry, exe, &update);
        assert_eq!(key.get_string("UninstallString").unwrap(), "other.exe");
        assert!(key.get_string("ModifyPath").is_err());
        assert_eq!(key.get_u32("NoModify").unwrap(), 1);
        key.set_string("UninstallString", r#""C:\Custom Folder\Update.exe" --uninstall"#).unwrap();
        register_for(&entry, exe, &update);
        register_for(&entry, exe, &update);
        assert_eq!(key.get_string("UninstallString").unwrap(), r#""C:\Custom Folder\Update.exe" --uninstall"#);
        assert_eq!(key.get_u32("NoModify").unwrap(), 0);
        assert_eq!(key.get_string("ModifyPath").unwrap(), format!("\"{}\" {ARG}", exe.display()));
        assert_eq!(key.get_string("QuietUninstallString").unwrap(), "silent");
        CURRENT_USER.remove_tree(entry).unwrap();
    }

    #[test]
    fn updater_belongs_to_the_running_install() {
        assert_eq!(updater(Path::new(r"D:\Custom Folder\current\rustyfiles.exe")), Some(PathBuf::from(r"D:\Custom Folder\Update.exe")));
        assert!(updater(Path::new(r"D:\Downloads\rustyfiles.exe")).is_none());
        assert!(updater(Path::new(r"D:\current\other.exe")).is_none());
    }

    // A new literal path in either profile should make the author choose a cleanup policy.
    // Named constants and paths built across statements need the explicit cases below too.
    #[test]
    fn profile_paths_have_a_cleanup_policy() {
        fn check(dir: &Path) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let entry = entry.unwrap();
                let path = entry.path();
                if entry.file_type().unwrap().is_dir() {
                    check(&path);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    let source = std::fs::read_to_string(&path).unwrap();
                    for line in source.lines() {
                        for root in ["app_dir()", "local_data_dir()"] {
                            let Some((_, tail)) = line.split_once(root) else { continue };
                            let Some((_, literal)) = tail.split_once(".join(\"") else { continue };
                            let Some((name, _)) = literal.split_once('"') else { continue };
                            assert!(PROFILE_DIRS.contains(&name) || TRANSIENT.contains(&name) || preference(name),
                                "unclassified profile path {name} in {}", path.display());
                        }
                    }
                }
            }
        }
        let app = Path::new(env!("CARGO_MANIFEST_DIR"));
        check(&app.join("src"));
        check(&app.join("../rf-settings/src"));
    }

    #[test]
    fn only_owned_files_are_removed_and_preferences_require_consent() {
        let root = std::env::temp_dir().join(format!("rf-uninstall-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let keep = [
            "themes/theme.toml", "settings.toml", "settings.toml.bak-2026-12-23",
            "rclone/rclone.conf", "ferry/trusted.json", "wallpapers/image.png", "dock-pins/app.lnk",
            "jobs/job", "dock-pins.json", "start-pins.json", "apps.json", "folder-defaults.json",
            "log-filter.txt", "tray-order.json", "dock-recents.json", "calendar-1234567890abcdef.ics",
        ];
        let untouched = ["notes.txt", "personal/file", "calendar-personal.ics", "taskbar-autohide-before",
            "explorer-icons-hidden.txt", "desktop-colour-original.txt"];
        for name in keep.into_iter().chain(untouched).chain(["rustyfiles.log"]) {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "test").unwrap();
        }
        clean(&root, false).unwrap();
        assert!(!root.join("rustyfiles.log").exists());
        for name in keep { assert!(root.join(name).is_file(), "{name}"); }
        clean(&root, true).unwrap();
        clean(&root, true).unwrap();
        for name in keep { assert!(!root.join(name).exists(), "{name}"); }
        for name in untouched { assert_eq!(std::fs::read(root.join(name)).unwrap(), b"test"); }
        std::fs::remove_dir_all(root).unwrap();
    }
}
