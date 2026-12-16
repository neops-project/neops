//! Digging into the network: who is talking, then each socket of one of them.

use std::collections::HashMap;
use std::net::IpAddr;

use super::{Context, Goto, Item, Level, Listing};
use crate::display::program_name;
use crate::live::performance::format_rate;
use crate::sockets::{self, Owner, Socket, State};
use crate::ui::*;

/// The sockets of each owner: programs we can see first, the busiest on top.
fn by_owner(context: &Context) -> Vec<(Owner, Vec<Socket>)> {
    let holders = sockets::holders(context.processes);
    let mut owners: HashMap<Owner, Vec<Socket>> = HashMap::new();
    for socket in sockets::read() {
        let owner = sockets::owner(&socket, &holders);
        owners.entry(owner).or_default().push(socket);
    }
    let mut owners: Vec<(Owner, Vec<Socket>)> = owners.into_iter().collect();
    owners.sort_by_key(|(owner, sockets)| {
        let (rank, id) = match *owner {
            Owner::Process(pid) => (0, pid),
            Owner::User(uid) => (1, uid),
            Owner::Nobody => (2, 0),
        };
        (rank, usize::MAX - sockets.len(), id)
    });
    for (_, sockets) in &mut owners {
        sockets.sort_by_key(|s| (s.state, s.local.port(), s.remote));
    }
    owners
}

/// The name of an owner, for lists and for the path bar.
pub fn owner_name(owner: Owner, context: &Context) -> String {
    match owner {
        Owner::Process(pid) => context
            .processes
            .iter()
            .find(|p| p.pid == pid)
            .map_or("?".to_string(), |p| narrow(&program_name(&p.command))),
        Owner::User(uid) => format!(
            "(programs of {})",
            context
                .users
                .get(&uid)
                .cloned()
                .unwrap_or_else(|| format!("user {uid}"))
        ),
        Owner::Nobody => "(closing connections)".to_string(),
    }
}

/// From where a listening socket can be reached.
fn reach(address: IpAddr) -> String {
    if address.is_unspecified() {
        "open to the network".to_string()
    } else if address.is_loopback() {
        "only this computer".to_string()
    } else {
        format!("on {address}")
    }
}

/// Whether other computers may connect to it.
fn is_exposed(socket: &Socket) -> bool {
    socket.state == State::Listening && !socket.local.ip().is_loopback()
}

fn with_name(port: u16) -> String {
    sockets::port_name(port).map_or(port.to_string(), |name| format!("{port} {name}"))
}

/// A few words on what an owner is doing.
fn summary(sockets: &[Socket]) -> String {
    let mut ports: Vec<u16> = sockets
        .iter()
        .filter(|s| s.state == State::Listening)
        .map(|s| s.local.port())
        .collect();
    ports.dedup();
    if !ports.is_empty() {
        let ports: Vec<String> = ports.into_iter().map(with_name).collect();
        return format!("serves port {}", ports.join(", "));
    }
    match sockets.iter().find(|s| s.state == State::Connected) {
        Some(s) => format!("talks to {}", s.remote),
        None => match sockets.iter().filter(|s| s.protocol == "udp").count() {
            0 => String::new(),
            udp => counted(udp, "UDP socket", "UDP sockets"),
        },
    }
}

/// A small chart of the latest rates, scaled to their peak.
fn trend(series: &std::collections::VecDeque<f64>, room: usize) -> Line {
    let skip = series.len().saturating_sub(room);
    let peak = series
        .iter()
        .skip(skip)
        .copied()
        .fold(16.0 * 1024.0, f64::max);
    let chart: String = series
        .iter()
        .skip(skip)
        .map(|&value| column(value / peak * 100.0))
        .collect();
    let now = series.back().copied().unwrap_or(0.0);
    vec![
        span(BOLD, format!("{:>12}  ", format_rate(now))),
        span(CYAN, chart),
    ]
}

pub fn overview(context: &Context) -> Listing {
    let owners = by_owner(context);
    let all: Vec<&Socket> = owners.iter().flat_map(|(_, sockets)| sockets).collect();
    let count = |state| all.iter().filter(|s| s.state == state).count();
    let room = context.columns.saturating_sub(28);

    let mut received = vec![span(MUTED, "received")];
    received.extend(trend(&context.series.received, room));
    let mut sent = vec![span(MUTED, "sent    ")];
    sent.extend(trend(&context.series.sent, room));
    let mut about = vec![
        received,
        sent,
        vec![span(
            TEXT,
            format!(
                "{} connected · {} listening · {} closing · {} UDP",
                count(State::Connected),
                count(State::Listening),
                count(State::Closing),
                count(State::Open),
            ),
        )],
    ];
    let exposed = all.iter().filter(|s| is_exposed(s)).count();
    about.push(vec![span(
        if exposed > 0 { WARN } else { GOOD },
        match exposed {
            1 => "1 listening socket accepts connections from other computers".to_string(),
            n => format!("{n} listening sockets accept connections from other computers"),
        },
    )]);
    if owners.iter().any(|(o, _)| matches!(o, Owner::User(_))) {
        about.push(vec![span(
            MUTED,
            "Which program holds a socket of another user is only visible to root.",
        )]);
    }

    let mut listing = Listing::new(
        "Network".to_string(),
        about,
        "Who is talking · enter for the sockets",
        format!(
            "{:<24} {:>7} {:>5} {:>6}  WHAT",
            "PROGRAM", "PID", "CONN", "LISTEN"
        ),
    );
    for (owner, sockets) in &owners {
        let pid = match *owner {
            Owner::Process(pid) => Some(pid),
            _ => None,
        };
        let count = |state| sockets.iter().filter(|s| s.state == state).count();
        let row = vec![
            span(
                if pid.is_some() { TEXT } else { MUTED },
                format!("{:<24} ", truncate(&owner_name(*owner, context), 24)),
            ),
            span(
                CYAN,
                format!("{:>7} ", pid.map_or("-".to_string(), |p| p.to_string())),
            ),
            span(TEXT, format!("{:>5} ", count(State::Connected))),
            span(TEXT, format!("{:>6}  ", count(State::Listening))),
            span(MUTED, summary(sockets)),
        ];
        let item = Item::new(
            format!("{owner:?}"),
            Goto::Level(Level::Sockets(*owner)),
            "A socket is one end of a connection. Programs read and write it like a file.",
        );
        listing.add(item.of(pid), row);
    }
    listing
}

pub fn of_owner(context: &Context, owner: Owner) -> Listing {
    let sockets = by_owner(context)
        .into_iter()
        .find(|(o, _)| *o == owner)
        .map(|(_, sockets)| sockets)
        .unwrap_or_default();
    let pid = match owner {
        Owner::Process(pid) => Some(pid),
        _ => None,
    };
    let process = context.processes.iter().find(|p| Some(p.pid) == pid);
    let mut about = Vec::new();
    if let Some(process) = process {
        about.push(vec![span(MUTED, narrow(&process.command))]);
    }
    about.push(vec![span(
        TEXT,
        counted(sockets.len(), "socket", "sockets"),
    )]);

    let mut listing = Listing::new(
        owner_name(owner, context),
        about,
        "Sockets",
        format!("{:<5} {:<11} {:<14} OTHER END", "KIND", "STATE", "OUR PORT"),
    );
    for socket in &sockets {
        let other = match socket.state {
            State::Listening | State::Open => reach(socket.local.ip()),
            _ => {
                let name = sockets::port_name(socket.remote.port());
                format!("{}  {}", socket.remote, name.unwrap_or(""))
            }
        };
        let row = vec![
            span(MUTED, format!("{:<5} ", socket.protocol)),
            span(
                match socket.state {
                    State::Listening => BLUE,
                    State::Connected => GOOD,
                    _ => MUTED,
                },
                format!("{:<11} ", socket.state.name()),
            ),
            span(TEXT, format!("{:<14} ", with_name(socket.local.port()))),
            span(if is_exposed(socket) { WARN } else { TEXT }, other),
        ];
        let key = format!(
            "{} {} {} {}",
            socket.protocol, socket.local, socket.remote, socket.inode
        );
        let goto = pid.map_or(Goto::Nothing, Goto::Details);
        listing.add(
            Item::new(key, goto, socket.state.explanation()).of(pid),
            row,
        );
    }
    listing
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_who_can_connect() {
        assert_eq!(reach("0.0.0.0".parse().unwrap()), "open to the network");
        assert_eq!(reach("::1".parse().unwrap()), "only this computer");
        assert_eq!(reach("10.0.0.2".parse().unwrap()), "on 10.0.0.2");
    }
}
