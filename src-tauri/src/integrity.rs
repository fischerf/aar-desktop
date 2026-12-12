//! Low integrity labels aar may have set (Windows).
//!
//! aar's `windows` sandbox gives its workspace an inheritable *Low* mandatory
//! label (`icacls <dir> /setintegritylevel (OI)(CI)Low`). Older aar versions
//! used the working folder – for the widget the home folder – so the label
//! spread through the whole profile. A program started from a Low-labelled file
//! runs with Low integrity: downloaded installers can no longer write to
//! Program Files, the registry or most of the profile ("I can't install apps").
//!
//! The widget only touches folders aar can have labelled for it:
//! * `home` / `workdir`: the home folder and the working folder (older aar
//!   versions stamped the working folder; the widget used the home folder) –
//!   a label there is always a mistake → card at start with "Repair";
//! * `sandbox`: workspaces aar recorded in `~/.aar/windows_sandbox_folders.json`
//!   (new, empty folders the user agreed to) → listed in the settings with
//!   "Reset".
//!
//! Removing the explicit label makes Windows recompute the inherited labels of
//! the whole tree (back to Medium). Labels inherited from elsewhere, or set on
//! other folders, are not Aar's and stay as they are.

use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    pub path: String,
    /// "home" | "workdir" | "sandbox"
    pub source: &'static str,
    /// The folder has a Low label …
    pub low: bool,
    /// … set on the folder itself (only then can removing it help).
    pub explicit: bool,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub folders: Vec<Folder>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepairRow {
    pub path: String,
    /// "removed" | "skipped" (not one of Aar's labelled folders) | "error: …"
    pub outcome: String,
}

pub const RECORD_NAME: &str = "windows_sandbox_folders.json";

/// Some(explicit) if the SDDL label part carries a Low label (`…;;;LW)`), else None.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn low_label(sddl: &str) -> Option<bool> {
    for ace in sddl.split('(').skip(1) {
        let fields: Vec<&str> = ace.trim_end_matches(')').split(';').collect();
        if fields.len() >= 6 && fields[0] == "ML" && fields[5].eq_ignore_ascii_case("LW") {
            return Some(!fields[1].to_ascii_uppercase().contains("ID"));
        }
    }
    None
}

/// Folders aar recorded as `windows` sandbox workspaces (`{"folders": [...]}`).
pub fn recorded(home: &Path) -> Vec<PathBuf> {
    std::fs::read_to_string(home.join(".aar").join(RECORD_NAME))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get("folders").and_then(|f| f.as_array()).cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|x| x.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .collect()
}

fn same(a: &Path, b: &Path) -> bool {
    let n = |p: &Path| p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase();
    n(a) == n(b)
}

/// The folders to look at, without duplicates (first source wins).
pub fn candidates(home: &Path, workdirs: &[PathBuf], sandbox: &[PathBuf]) -> Vec<(PathBuf, &'static str)> {
    let mut out: Vec<(PathBuf, &'static str)> = Vec::new();
    let all = std::iter::once((home.to_path_buf(), "home"))
        .chain(workdirs.iter().map(|p| (p.clone(), "workdir")))
        .chain(sandbox.iter().map(|p| (p.clone(), "sandbox")));
    for (p, source) in all {
        if !p.as_os_str().is_empty() && !out.iter().any(|(q, _)| same(q, &p)) {
            out.push((p, source));
        }
    }
    out
}

pub fn check_with(list: &[(PathBuf, &'static str)], read: &dyn Fn(&Path) -> Option<bool>) -> Report {
    Report {
        folders: list
            .iter()
            .filter(|(p, _)| p.is_dir())
            .map(|(p, source)| {
                let label = read(p);
                Folder {
                    path: p.to_string_lossy().into_owned(),
                    source,
                    low: label.is_some(),
                    explicit: label == Some(true),
                }
            })
            .collect(),
    }
}

fn read_label(p: &Path) -> Option<bool> {
    #[cfg(windows)]
    {
        win::label_sddl(p).as_deref().and_then(low_label)
    }
    #[cfg(not(windows))]
    {
        let _ = p;
        None
    }
}

/// Home folder, working folders, recorded sandbox folders – and their labels.
pub fn check(home: &Path, workdirs: &[PathBuf]) -> Report {
    if !cfg!(windows) {
        return Report::default();
    }
    check_with(&candidates(home, workdirs, &recorded(home)), &read_label)
}

/// Remove the explicit Low label of `paths` – only folders `check` lists with
/// one (the webview cannot name arbitrary folders).
pub fn repair(home: &Path, workdirs: &[PathBuf], paths: &[String]) -> Vec<RepairRow> {
    let report = check(home, workdirs);
    paths
        .iter()
        .map(|p| {
            let ours = report.folders.iter().any(|f| f.explicit && same(Path::new(&f.path), Path::new(p)));
            let outcome = if !ours {
                "skipped".to_string()
            } else {
                match remove_label(Path::new(p)) {
                    Ok(()) => "removed".to_string(),
                    Err(e) => format!("error: {e}"),
                }
            };
            RepairRow { path: p.clone(), outcome }
        })
        .collect()
}

fn remove_label(p: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        win::remove_label(p).map_err(|code| std::io::Error::from_raw_os_error(code as i32).to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = p;
        Err("Windows only".into())
    }
}

#[cfg(windows)]
mod win {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Authorization::{
        ConvertSecurityDescriptorToStringSecurityDescriptorW, GetNamedSecurityInfoW, SetNamedSecurityInfoW,
        SE_FILE_OBJECT,
    };
    use windows::Win32::Security::{InitializeAcl, ACL, ACL_REVISION, LABEL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR};

    fn wide(p: &Path) -> Vec<u16> {
        p.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
    }

    /// The label part of *path*'s security descriptor (`S:(ML;…)`), None if unreadable.
    pub fn label_sddl(path: &Path) -> Option<String> {
        let name = wide(path);
        let mut sd = PSECURITY_DESCRIPTOR::default();
        unsafe {
            let err = GetNamedSecurityInfoW(
                PCWSTR(name.as_ptr()),
                SE_FILE_OBJECT,
                LABEL_SECURITY_INFORMATION,
                None,
                None,
                None,
                None,
                &mut sd,
            );
            if err.is_err() {
                return None;
            }
            let mut text = PWSTR::null();
            let ok = ConvertSecurityDescriptorToStringSecurityDescriptorW(
                sd,
                1,
                LABEL_SECURITY_INFORMATION,
                &mut text,
                None,
            );
            let out = if ok.is_ok() { text.to_string().ok() } else { None };
            if !text.is_null() {
                LocalFree(Some(HLOCAL(text.0 as _)));
            }
            LocalFree(Some(HLOCAL(sd.0)));
            out
        }
    }

    /// Replace the label of *path* by an empty one; Windows then recomputes the
    /// inherited labels below it. Err = Win32 error code.
    pub fn remove_label(path: &Path) -> Result<(), u32> {
        let name = wide(path);
        let mut buf = [0u64; 8];
        let acl = buf.as_mut_ptr() as *mut ACL;
        unsafe {
            InitializeAcl(acl, std::mem::size_of_val(&buf) as u32, ACL_REVISION).map_err(|e| e.code().0 as u32)?;
            let err = SetNamedSecurityInfoW(
                PCWSTR(name.as_ptr()),
                SE_FILE_OBJECT,
                LABEL_SECURITY_INFORMATION,
                None,
                None,
                None,
                Some(acl),
            );
            if err.is_err() {
                return Err(err.0);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_low_labels() {
        assert_eq!(low_label("S:(ML;OICI;NW;;;LW)"), Some(true));
        assert_eq!(low_label("S:AI(ML;OICIID;NW;;;LW)"), Some(false));
        assert_eq!(low_label("S:(ML;OICI;NW;;;ME)"), None);
        assert_eq!(low_label("S:AINO_ACCESS_CONTROL"), None);
        assert_eq!(low_label(""), None);
    }

    #[test]
    fn candidates_are_home_workdirs_and_recorded_folders() {
        let home = PathBuf::from(r"C:\Users\max");
        let wd = [PathBuf::from(r"C:\Users\max\Documents\Aar"), PathBuf::from(r"c:\users\max\")];
        let sb = [PathBuf::from(r"C:/Users/max/aar-sandbox"), PathBuf::from(r"C:\Users\max\Documents\Aar")];
        let c = candidates(&home, &wd, &sb);
        let got: Vec<(String, &str)> = c.iter().map(|(p, s)| (p.to_string_lossy().into_owned(), *s)).collect();
        assert_eq!(
            got,
            [
                (r"C:\Users\max".to_string(), "home"),
                (r"C:\Users\max\Documents\Aar".to_string(), "workdir"),
                (r"C:/Users/max/aar-sandbox".to_string(), "sandbox"),
            ]
        );
    }

    #[test]
    fn reads_the_sandbox_record() {
        let home = std::env::temp_dir().join(format!("aar-ui-integrity-{}", std::process::id()));
        std::fs::create_dir_all(home.join(".aar")).unwrap();
        assert!(recorded(&home).is_empty());
        std::fs::write(home.join(".aar").join(RECORD_NAME), r#"{"folders": ["D:/box", "", 3]}"#).unwrap();
        assert_eq!(recorded(&home), [PathBuf::from("D:/box")]);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn report_marks_explicit_and_inherited_labels() {
        let dir = std::env::temp_dir();
        let missing = dir.join("aar-ui-integrity-missing-dir");
        let list = [(dir.clone(), "home"), (missing, "sandbox")];
        let r = check_with(&list, &|_| Some(false));
        assert_eq!(r.folders.len(), 1, "missing folders are left out");
        assert!(r.folders[0].low && !r.folders[0].explicit);
        let r = check_with(&list[..1], &|_| None);
        assert!(!r.folders[0].low);
    }
}
