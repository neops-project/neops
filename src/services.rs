//! Services and applications, which systemd keeps apart with control groups.

use crate::process::{read_lossy, sanitize};

/// The control group of the service or application in `/proc/<pid>/cgroup`.
fn parse_unit(text: &str) -> Option<String> {
    let path = text.lines().find_map(|line| line.strip_prefix("0::"))?;
    let parts: Vec<&str> = path.split('/').collect();
    let last = parts
        .iter()
        .rposition(|part| part.ends_with(".service") || part.ends_with(".scope"))?;
    Some(parts[..=last].join("/"))
}

/// `None` for kernel threads and on systems without control groups.
pub fn unit(pid: u32) -> Option<String> {
    parse_unit(&read_lossy(&format!("/proc/{pid}/cgroup"))?)
}

/// A readable name for a control group.
pub fn name(path: &str) -> String {
    let unit = path.rsplit('/').next().unwrap_or(path);
    let unit = sanitize(&unit.replace("\\x2d", "-"));
    let unit = unit
        .strip_suffix(".service")
        .or_else(|| unit.strip_suffix(".scope"))
        .unwrap_or(&unit);
    if unit == "init" {
        let user = path.contains("user@");
        return if user { "systemd (user)" } else { "systemd" }.to_string();
    }
    if let Some(number) = unit.strip_prefix("session-") {
        return format!("login session {number}");
    }
    let Some(mut app) = unit.strip_prefix("app-") else {
        return unit.to_string();
    };
    let flatpak = app.starts_with("flatpak-");
    app = app.strip_prefix("flatpak-").unwrap_or(app);
    app = app.strip_suffix("@autostart").unwrap_or(app);
    // A number at the end only tells starts of the same application apart.
    if let Some((start, end)) = app.rsplit_once('-') {
        if !end.is_empty() && end.chars().all(|c| c.is_ascii_digit()) {
            app = start;
        }
    }
    if flatpak {
        format!("{app} (flatpak)")
    } else {
        app.to_string()
    }
}

/// Who started it.
pub fn kind(path: &str) -> &'static str {
    if path.starts_with("/system.slice") {
        "system"
    } else if path.contains("/app.slice/") {
        "app"
    } else if path.contains("user@") {
        "desktop"
    } else if path.starts_with("/user.slice") {
        "login"
    } else {
        "system"
    }
}

/// The memory the kernel charges to the group, which includes file cache.
pub fn memory_kib(path: &str) -> Option<u64> {
    let bytes = read_lossy(&format!("/sys/fs/cgroup{path}/memory.current"))?;
    Some(bytes.trim().parse::<u64>().ok()? / 1024)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_unit() {
        let text = "0::/user.slice/user@1000.service/app.slice/app-a.scope/worker\n";
        assert_eq!(
            parse_unit(text).unwrap(),
            "/user.slice/user@1000.service/app.slice/app-a.scope"
        );
        assert_eq!(parse_unit("0::/\n"), None);
    }

    #[test]
    fn names_units() {
        assert_eq!(name("/system.slice/nginx.service"), "nginx");
        assert_eq!(
            name("/a/app.slice/app-flatpak-org.kde.konsole-36180.scope"),
            "org.kde.konsole (flatpak)"
        );
        assert_eq!(name("/a/app-steam-app54-10217.scope"), "steam-app54");
        assert_eq!(name("/user.slice/session-3.scope"), "login session 3");
        assert_eq!(name("/init.scope"), "systemd");
        assert_eq!(kind("/system.slice/nginx.service"), "system");
        assert_eq!(kind("/user.slice/user@1.service/app.slice/x.scope"), "app");
    }
}
