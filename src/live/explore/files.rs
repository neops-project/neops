//! Digging into files: the filesystems, who uses one, and which files.

use super::{Context, Goto, Item, Level, Listing};
use crate::display::{format_memory, program_name};
use crate::files::{self, OpenFile};
use crate::process::Process;
use crate::system::Mount;
use crate::ui::*;

struct User<'a> {
    process: &'a Process,
    files: Vec<OpenFile>,
}

/// Every process with its open files, and how many we may not look into.
fn scan<'a>(context: &Context<'a>) -> (Vec<User<'a>>, usize) {
    let mut users = Vec::new();
    let mut hidden = 0;
    for process in context.processes {
        match files::open_files(process.pid) {
            Some(files) => users.push(User { process, files }),
            // Kernel threads have no files to speak of.
            None if !process.command.starts_with('[') => hidden += 1,
            None => {}
        }
    }
    (users, hidden)
}

fn hidden_note(hidden: usize) -> Line {
    vec![span(
        MUTED,
        format!("{hidden} processes, mostly of other users, do not let us see their files."),
    )]
}

fn fill_line(mount: &Mount, cells: usize) -> Line {
    let mut line = meter(mount.used_percent / 100.0, cells, heat(mount.used_percent));
    line.push(span(TEXT, format!(" {:>3.0}%", mount.used_percent)));
    line.push(span(
        MUTED,
        format!(
            "  {} free of {}",
            format_memory(mount.free_kib),
            format_memory(mount.size_kib)
        ),
    ));
    line
}

pub fn filesystems(context: &Context) -> Listing {
    let (users, hidden) = scan(context);
    // Deleted files only give back their space once they are closed.
    let mut held: Vec<(u64, &Process, &str)> = Vec::new();
    for user in &users {
        for file in &user.files {
            let on_disk = context.mounts.iter().any(|m| m.device == file.device);
            if file.deleted && on_disk && !held.iter().any(|(_, _, path)| *path == file.path) {
                held.push((file.size_kib, user.process, &file.path));
            }
        }
    }
    held.sort_by_key(|&(size, ..)| std::cmp::Reverse(size));
    let total: u64 = held.iter().map(|&(size, ..)| size).sum();

    let mut about = vec![match held.first() {
        Some((size, process, _)) if total >= 1024 => vec![span(
            WARN,
            format!(
                "{} in deleted files is still held open, {} of it by {} ({})",
                format_memory(total),
                format_memory(*size),
                narrow(&program_name(&process.command)),
                process.pid
            ),
        )],
        _ => vec![span(GOOD, "No large deleted files are being held open.")],
    }];
    about.push(hidden_note(hidden));

    let mut listing = Listing::new(
        "Filesystems".to_string(),
        about,
        "Mounted disks · enter to see who uses one",
        format!("{:<16} FILL", "MOUNTED AT"),
    );
    for mount in context.mounts {
        let mut row = vec![span(
            BOLD,
            format!("{:<16} ", truncate(&narrow(&mount.path), 16)),
        )];
        row.extend(fill_line(
            mount,
            context.columns.saturating_sub(68).clamp(8, 30),
        ));
        row.push(span(
            FAINT,
            format!("  {} {}", mount.kind, narrow(&mount.source)),
        ));
        let item = Item::new(
            mount.path.clone(),
            Goto::Level(Level::Mount(mount.path.clone())),
            "A filesystem turns the blocks of a partition into files and folders. It \
             appears as a folder where it is mounted.",
        );
        listing.add(item, row);
    }
    listing
}

pub fn users_of(context: &Context, path: &str) -> Listing {
    let Some(mount) = context.mounts.iter().find(|m| m.path == path) else {
        return Listing::gone("This filesystem is no longer mounted.");
    };
    let (users, hidden) = scan(context);
    let mut users: Vec<(&Process, Vec<&OpenFile>)> = users
        .iter()
        .map(|u| {
            let here = u.files.iter().filter(|f| f.device == mount.device);
            (u.process, here.collect::<Vec<_>>())
        })
        .filter(|(_, files)| !files.is_empty())
        .collect();
    users.sort_by_key(|(p, files)| (usize::MAX - files.len(), p.pid));

    let about = vec![
        fill_line(mount, context.columns.saturating_sub(48).clamp(8, 40)),
        vec![span(
            MUTED,
            format!("{} on {}", mount.kind, narrow(&mount.source)),
        )],
        vec![span(
            MUTED,
            "These are the files in use now, not everything that takes up space.",
        )],
        hidden_note(hidden),
    ];
    let mut listing = Listing::new(
        format!("Filesystem {}", narrow(path)),
        about,
        "Programs with files open here · enter for the files",
        format!(
            "{:<24} {:>7} {:>6} {:>8} {:>10}",
            "PROGRAM", "PID", "OPEN", "WRITING", "SIZE"
        ),
    );
    for (process, files) in users {
        let writing = files.iter().filter(|f| f.writes).count();
        let size: u64 = files.iter().map(|f| f.size_kib).sum();
        let row = vec![
            span(
                TEXT,
                format!(
                    "{:<24} ",
                    truncate(&narrow(&program_name(&process.command)), 24)
                ),
            ),
            span(CYAN, format!("{:>7} ", process.pid)),
            span(TEXT, format!("{:>6} ", files.len())),
            span(
                if writing > 0 { WARN } else { MUTED },
                format!("{writing:>8} "),
            ),
            span(TEXT, format!("{:>10}", format_memory(size))),
        ];
        let item = Item::new(
            process.pid.to_string(),
            Goto::Level(Level::OpenFiles(process.pid, path.to_string())),
            "An open file is reached through a file descriptor, a small number the \
             kernel hands the program.",
        );
        listing.add(item.of(Some(process.pid)), row);
    }
    listing
}

/// Keeps the end of a long path, which names the file.
fn tail(path: &str, room: usize) -> String {
    let length = path.chars().count();
    if length <= room {
        return path.to_string();
    }
    let kept: String = path.chars().skip(length + 1 - room).collect();
    format!("…{kept}")
}

pub fn of_process(context: &Context, pid: u32, path: &str) -> Listing {
    let (Some(mount), Some(process)) = (
        context.mounts.iter().find(|m| m.path == path),
        context.processes.iter().find(|p| p.pid == pid),
    ) else {
        return Listing::gone("This process has exited.");
    };
    let mut files: Vec<OpenFile> = files::open_files(pid).unwrap_or_default();
    files.retain(|f| f.device == mount.device);
    files.sort_by(|a, b| b.size_kib.cmp(&a.size_kib).then(a.path.cmp(&b.path)));

    let mut listing = Listing::new(
        format!(
            "{} · files on {}",
            narrow(&program_name(&process.command)),
            narrow(path)
        ),
        vec![
            vec![span(MUTED, narrow(&process.command))],
            vec![span(
                TEXT,
                counted(files.len(), "file open here", "files open here"),
            )],
        ],
        "Open files, largest first",
        format!("{:>9}  {:<10}  PATH", "SIZE", "MODE"),
    );
    let room = context.columns.saturating_sub(4 + 23);
    for file in &files {
        let mode = match (file.deleted, file.reads, file.writes) {
            (true, ..) => "deleted",
            (_, true, true) => "read+write",
            (_, _, true) => "write",
            _ => "read",
        };
        let row = vec![
            span(TEXT, format!("{:>9}  ", format_memory(file.size_kib))),
            span(
                if file.writes || file.deleted {
                    WARN
                } else {
                    MUTED
                },
                format!("{mode:<10}  "),
            ),
            span(TEXT, tail(&narrow(&file.path), room)),
        ];
        let item = Item::new(
            file.path.clone(),
            Goto::Details(pid),
            "Reading keeps the file's blocks in the page cache. Writes go there first \
             and reach the disk a little later.",
        );
        listing.add(item.of(Some(pid)), row);
    }
    listing
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_file_name() {
        assert_eq!(tail("/a/b/name", 20), "/a/b/name");
        assert_eq!(tail("/very/long/folder/name", 8), "…er/name");
    }
}
