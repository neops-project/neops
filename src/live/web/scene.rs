//! Arranges the web and draws it.

use std::collections::{BTreeMap, BTreeSet};

use super::braille::Dots;
use super::camera::Camera;
use super::world::{Flow, Key, World};
use crate::canvas::Rect;
use crate::display::format_memory;
use crate::ui::*;
use crate::watch::events::signal_name;

const CPU_DOT: &str = "38;5;217";
const TALK: &str = "38;5;110";
const DISK: &str = "38;5;180";
const START: &str = "1;38;5;255";
const SIGNAL: &str = "1;38;5;203";
const PARENT_LINE: &str = "38;5;238";
const LINK_LINE: &str = "38;5;60";
const PEER_LINE: &str = "38;5;239";

pub fn flow_style(flow: Flow) -> &'static str {
    match flow {
        Flow::Read => CYAN,
        Flow::Write => WARN,
        Flow::Received => GOOD,
        Flow::Sent => VIOLET,
        Flow::Talk => TALK,
        Flow::Disk => DISK,
        Flow::Cpu => CPU_DOT,
        Flow::Start => START,
        Flow::Signal(_) => SIGNAL,
    }
}

/// The programs, files and computers that there is room to show.
/// With `quiet`, also the programs that are doing nothing.
pub fn visible(world: &World, selected: Option<&Key>, room: usize, quiet: bool) -> BTreeSet<Key> {
    let layers = world.layers;
    let busy: BTreeSet<&Key> = world
        .particles
        .iter()
        .filter(|p| p.flow != Flow::Cpu)
        .flat_map(|p| [&p.from, &p.to])
        .collect();
    let score = |key: &Key| {
        let node = &world.nodes[key];
        let asked = if Some(key) == selected { 1e9 } else { 0.0 };
        let now = if busy.contains(key) { 1e6 } else { 0.0 };
        asked + now + node.heat * 1000.0 + node.cpu * 50.0 + (node.rss_kib as f64).sqrt() / 10.0
    };
    let best = |wanted: &dyn Fn(&Key) -> bool, count: usize| {
        let mut keys: Vec<&Key> = world.nodes.keys().filter(|k| wanted(k)).collect();
        keys.sort_by(|a, b| score(b).total_cmp(&score(a)));
        keys.into_iter().take(count).cloned().collect::<Vec<_>>()
    };
    let active = |key: &Key| {
        let node = &world.nodes[key];
        layers.idle || quiet || node.cpu >= 0.5 || node.heat > 0.05 || Some(key) == selected
    };

    let mut shown: BTreeSet<Key> = best(&|k| matches!(k, Key::Program(_)) && active(k), room)
        .into_iter()
        .collect();
    // Keep the chain back to the first program, so that the web holds together.
    let mut waiting: Vec<Key> = shown.iter().cloned().collect();
    while let Some(Key::Program(name)) = waiting.pop() {
        if let Some(parent) = world.parents.get(&name) {
            let parent = Key::Program(parent.clone());
            if world.nodes.contains_key(&parent) && shown.insert(parent.clone()) {
                waiting.push(parent);
            }
        }
    }
    if layers.files {
        shown.extend(best(
            &|k| matches!(k, Key::File(_)),
            (room / 5).clamp(6, 18),
        ));
        shown.extend(best(&|k| matches!(k, Key::Disk), 1));
    }
    if layers.network {
        shown.extend(best(
            &|k| matches!(k, Key::Host(_)),
            (room / 6).clamp(5, 14),
        ));
    }
    if layers.cpu {
        shown.extend(best(&|k| matches!(k, Key::Core(_)), usize::MAX));
    }
    shown
}

/// Places in a column on one side: how many there are, for files and hosts.
const FILE_PLACES: usize = 18;
const HOST_PLACES: usize = 14;

/// The angle and ring of each program: a family tree seen from above, with the
/// first programs near the middle and their descendants further out.
fn family_tree(world: &World) -> BTreeMap<&str, (f64, f64)> {
    let programs: BTreeSet<&str> = world
        .nodes
        .keys()
        .filter_map(|key| match key {
            Key::Program(name) => Some(name.as_str()),
            _ => None,
        })
        .collect();
    // A parent counts if it is there and does not lead back in a circle.
    let parent = |name: &str| {
        let direct = world.parents.get(name).map(String::as_str);
        let direct = direct.filter(|p| programs.contains(p))?;
        let mut seen = BTreeSet::from([name]);
        let mut at = Some(direct);
        while let Some(current) = at {
            if !seen.insert(current) {
                return None;
            }
            at = world.parents.get(current).map(String::as_str);
        }
        Some(direct)
    };
    let mut children: BTreeMap<Option<&str>, Vec<&str>> = BTreeMap::new();
    for &name in &programs {
        children.entry(parent(name)).or_default().push(name);
    }

    // Each branch gets a part of the circle according to its leaves. Those
    // that are shown need more room than the specks.
    let room = |name: &str| {
        let node = &world.nodes[&Key::Program(name.to_string())];
        if node.featured {
            6
        } else {
            1
        }
    };
    fn leaves<'a>(
        name: &'a str,
        children: &BTreeMap<Option<&'a str>, Vec<&'a str>>,
        room: &dyn Fn(&str) -> usize,
    ) -> usize {
        children.get(&Some(name)).map_or(room(name), |own| {
            let below: usize = own.iter().map(|c| leaves(c, children, room)).sum();
            below.max(room(name))
        })
    }
    let mut places = BTreeMap::new();
    let roots = children.get(&None).cloned().unwrap_or_default();
    let mut waiting = vec![(roots, std::f64::consts::PI, std::f64::consts::TAU, 0)];
    while let Some((names, from, span, depth)) = waiting.pop() {
        let total: usize = names.iter().map(|n| leaves(n, &children, &room)).sum();
        let mut at = from;
        for (i, name) in names.iter().enumerate() {
            let share = span * leaves(name, &children, &room) as f64 / total.max(1) as f64;
            // Neighbors are set apart a little, so that labels do not collide.
            let ring = 0.3 + 0.25 * depth as f64 + 0.1 * (i % 3) as f64;
            places.insert(*name, (at + share / 2.0, ring.min(1.0)));
            if let Some(own) = children.get(&Some(*name)) {
                waiting.push((own.clone(), at, share, depth + 1));
            }
            at += share;
        }
    }
    places
}

/// The order in which the places of a column are filled: from the middle out.
fn from_middle(slot: usize, places: usize) -> usize {
    let middle = places / 2;
    if slot.is_multiple_of(2) {
        (middle + slot / 2).min(places - 1)
    } else {
        middle.saturating_sub(slot / 2 + 1)
    }
}

/// Moves every node a step towards where it belongs. The programs in `base`,
/// which are those shown when zoomed out, get more room than the rest.
pub fn arrange(
    world: &mut World,
    shown: &BTreeSet<Key>,
    base: &BTreeSet<Key>,
    width: f64,
    height: f64,
) {
    let cores = world.cores.len().max(1);
    let ring = width.min(height) * 0.11;
    for key in base {
        if let Some(node) = world.nodes.get_mut(key) {
            node.featured = true;
        }
    }
    let tree: BTreeMap<String, (f64, f64)> = family_tree(world)
        .into_iter()
        .map(|(name, place)| (name.to_string(), place))
        .collect();

    // Files and computers keep their place in the column while they are shown.
    for (is_file, places) in [(true, FILE_PLACES), (false, HOST_PLACES)] {
        let of_kind = |key: &&Key| match key {
            Key::File(_) => is_file,
            Key::Host(_) => !is_file,
            _ => false,
        };
        let mut used: BTreeSet<usize> = shown
            .iter()
            .filter(of_kind)
            .filter_map(|key| world.nodes.get(key)?.slot)
            .collect();
        for key in shown.iter().filter(of_kind) {
            let Some(node) = world.nodes.get_mut(key) else {
                continue;
            };
            if node.slot.is_none() {
                let free = (0..places).find(|slot| !used.contains(slot));
                node.slot = free;
                used.extend(free);
            }
        }
    }

    for (key, node) in &mut world.nodes {
        if node.pinned {
            continue;
        }
        let target = match key {
            Key::Core(core) => {
                let angle = *core as f64 / cores as f64 * std::f64::consts::TAU;
                // The cores are fixed, without any gliding.
                node.x = 0.5 + angle.cos() * ring * 1.6 / width;
                node.y = 0.5 + angle.sin() * ring / height;
                continue;
            }
            Key::Disk => (0.02, 0.96),
            Key::Program(name) => {
                let Some(&(angle, radius)) = tree.get(name) else {
                    continue;
                };
                (
                    0.5 + angle.cos() * radius * 0.3,
                    0.5 + angle.sin() * radius * 0.47,
                )
            }
            Key::File(_) | Key::Host(_) => {
                let (x, places) = if matches!(key, Key::File(_)) {
                    (0.01, FILE_PLACES)
                } else {
                    (0.82, HOST_PLACES)
                };
                let Some(slot) = node.slot.filter(|_| shown.contains(key)) else {
                    node.slot = None;
                    continue;
                };
                let row = from_middle(slot, places);
                (x, (row as f64 + 0.5) / places as f64 * 0.9 + 0.02)
            }
        };
        node.x += (target.0 - node.x) * 0.2;
        node.y += (target.1 - node.y) * 0.2;
    }
}

/// Where a label would be, if the cells are still free.
struct Taken(Vec<bool>, usize);

impl Taken {
    fn claim(&mut self, column: usize, row: usize, length: usize) -> bool {
        let start = row * self.1 + column;
        if column + length > self.1 || self.0[start..start + length].contains(&true) {
            return false;
        }
        self.0[start..start + length].fill(true);
        true
    }
}

pub fn label(world: &World, key: &Key) -> String {
    match key {
        Key::Core(core) => format!("core {core}"),
        Key::Disk => "disk".to_string(),
        Key::Program(name) => truncate(&narrow(name), 18),
        Key::File(path) => {
            let name = path.rsplit('/').next().unwrap_or(path);
            truncate(&narrow(name), 20)
        }
        Key::Host(address) => {
            let secure = world.peers.iter().any(|(_, h)| h == key);
            let text = truncate(&address.to_string(), 22);
            if secure {
                text
            } else {
                format!("{text} ·")
            }
        }
    }
}

/// What the selected node is doing, in one line.
pub fn describe(world: &World, key: &Key) -> String {
    let Some(node) = world.nodes.get(key) else {
        return "gone".to_string();
    };
    let connected: BTreeSet<&Key> = world
        .links
        .iter()
        .chain(world.peers.iter())
        .chain(world.active.keys())
        .filter_map(|(a, b)| {
            if a == key {
                Some(b)
            } else if b == key {
                Some(a)
            } else {
                None
            }
        })
        .collect();
    let others = |wanted: fn(&Key) -> bool| {
        let names: Vec<String> = connected
            .iter()
            .filter(|k| wanted(k))
            .take(4)
            .map(|k| label(world, k))
            .collect();
        names.join(", ")
    };
    let mut parts = vec![label(world, key)];
    match key {
        Key::Program(_) => {
            parts.push(counted(node.members, "process", "processes"));
            parts.push(format!("{:.0}% CPU", node.cpu));
            parts.push(format_memory(node.rss_kib));
        }
        Key::File(path) => parts[0] = narrow(path),
        Key::Core(core) => parts.push(format!(
            "{:.0}% busy",
            world.cores.get(*core).copied().unwrap_or(0.0)
        )),
        _ => {}
    }
    if node.pinned {
        parts.insert(1, "pinned".to_string());
    }
    for (what, names) in [
        ("talks to", others(|k| matches!(k, Key::Program(_)))),
        ("files", others(|k| matches!(k, Key::File(_)))),
        ("network", others(|k| matches!(k, Key::Host(_)))),
    ] {
        if !names.is_empty() {
            parts.push(format!("{what} {names}"));
        }
    }
    parts.join(" · ")
}

pub struct Picture {
    pub lines: Vec<Line>,
    /// Where each node and its label are, for the mouse.
    pub hits: Vec<(Rect, Key)>,
    /// The cell of each node, also outside the picture, for the arrows.
    pub places: Vec<(Key, i64, i64)>,
    /// The overview shown when zoomed in.
    pub map: Option<Rect>,
    /// Zoom buttons, each acting like a key.
    pub buttons: Vec<(Rect, char)>,
}

/// The size of the overview in cells, including its frame.
const MAP: (usize, usize) = (24, 8);

pub fn draw(
    world: &World,
    shown: &BTreeSet<Key>,
    selected: Option<&Key>,
    camera: &Camera,
    columns: usize,
    rows: usize,
) -> Picture {
    let mut dots = Dots::new(columns, rows);
    let (width, height) = ((columns * 2) as f64, (rows * 4) as f64);
    let project = |x: f64, y: f64| camera.project((x, y), (width, height));
    let inside = |(x, y): (f64, f64)| x >= 0.0 && y >= 0.0 && x < width && y < height;
    let spot = |key: &Key| {
        let node = world.nodes.get(key).filter(|_| shown.contains(key))?;
        Some(project(node.x, node.y))
    };
    let line = |dots: &mut Dots, a: &Key, b: &Key, style, rank| {
        if let (Some(from), Some(to)) = (spot(a), spot(b)) {
            // A line that only passes through says nothing.
            if inside(from) || inside(to) {
                dots.line(from, to, style, rank);
            }
        }
    };

    // Every other program is a faint speck, so that all of them are there.
    for (key, node) in &world.nodes {
        if matches!(key, Key::Program(_)) && !shown.contains(key) {
            let (x, y) = project(node.x, node.y);
            dots.set(x, y, MUTED, 0);
        }
    }

    // The web: who started whom, then who is connected to whom.
    for (child, parent) in &world.parents {
        let (a, b) = (Key::Program(parent.clone()), Key::Program(child.clone()));
        line(&mut dots, &a, &b, PARENT_LINE, 1);
    }
    // Nearly everything has a socket to a few services, so these are many.
    if world.layers.links {
        for (a, b) in &world.links {
            line(&mut dots, a, b, LINK_LINE, 2);
        }
    }
    for (a, b) in &world.peers {
        line(&mut dots, a, b, PEER_LINE, 2);
    }
    for ((a, b), (heat, flow)) in &world.active {
        if *heat > 0.25 && *flow != Flow::Cpu {
            line(&mut dots, a, b, flow_style(*flow), 3);
        }
    }
    if let Some(selected) = selected {
        let parents = world
            .parents
            .iter()
            .map(|(c, p)| (Key::Program(p.clone()), Key::Program(c.clone())));
        let all = parents
            .chain(world.links.iter().cloned())
            .chain(world.peers.iter().cloned())
            .chain(world.active.keys().cloned());
        for (a, b) in all.filter(|(a, b)| a == selected || b == selected) {
            line(&mut dots, &a, &b, TITLE, 4);
        }
    }

    // What is moving, each with a short tail.
    let mut moving = Vec::new();
    for particle in &world.particles {
        let (Some(from), Some(to)) = (spot(&particle.from), spot(&particle.to)) else {
            continue;
        };
        if particle.progress < 0.0 {
            continue;
        }
        let point = |at: f64| {
            let at = at.max(0.0);
            (from.0 + (to.0 - from.0) * at, from.1 + (to.1 - from.1) * at)
        };
        let style = flow_style(particle.flow);
        dots.line(
            point(particle.progress - 0.12),
            point(particle.progress),
            style,
            6,
        );
        let head = point(particle.progress);
        for (dx, dy) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
            dots.set(head.0 + dx, head.1 + dy, style, 7);
        }
        moving.push((head, particle.flow));
    }

    // Nodes, the most important first, so that they get their labels.
    let mut order: Vec<&Key> = shown
        .iter()
        .filter(|k| world.nodes.contains_key(k))
        .collect();
    let weight = |key: &Key| {
        let node = &world.nodes[key];
        let kind = match key {
            Key::Program(_) => node.cpu * 4.0 + (node.rss_kib as f64).sqrt() / 40.0,
            Key::Host(_) => 15.0,
            Key::File(_) => 10.0,
            Key::Disk => 20.0,
            Key::Core(_) => 0.0,
        };
        let asked = if Some(key) == selected { 1e9 } else { 0.0 };
        // Whatever was just used comes before what only sits there.
        let used = if node.heat > 0.05 { 1000.0 } else { 0.0 };
        asked + used + node.heat * 100.0 + kind
    };
    order.sort_by(|a, b| weight(b).total_cmp(&weight(a)));

    let mut taken = Taken(vec![false; columns * rows], columns);
    // Keep the corners free for the zoom buttons and the overview.
    let buttons = zoom_buttons(columns);
    let corner = buttons.first().map_or(columns, |(area, _)| area.x);
    let zoom_text = format!("{:.1}× ", camera.zoom);
    let corner = corner.saturating_sub(zoom_text.chars().count());
    taken.claim(corner, 0, columns - corner);
    let map = (!camera.is_reset() && columns >= 70 && rows >= 16).then(|| Rect {
        x: columns - MAP.0,
        y: rows - MAP.1,
        w: MAP.0,
        h: MAP.1,
    });
    if let Some(map) = map {
        for row in map.y..map.y + map.h {
            taken.claim(map.x, row, map.w);
        }
    }

    let mut places = Vec::new();
    let mut hits = Vec::new();
    // The nodes that are inside the picture.
    let mut seen = Vec::new();
    for key in &order {
        let Some((x, y)) = spot(key) else {
            continue;
        };
        let cell = ((x / 2.0).floor() as i64, (y / 4.0).floor() as i64);
        places.push(((*key).clone(), cell.0, cell.1));
        if !inside((x, y)) {
            continue;
        }
        let (column, row) = (cell.0 as usize, cell.1 as usize);
        let node = &world.nodes[*key];
        let (glyph, style) = match key {
            Key::Core(core) => {
                let load = world.cores.get(*core).copied().unwrap_or(0.0);
                (crate::ui::column(load), heat(load))
            }
            Key::Disk => ('▣', DISK),
            Key::File(_) => ('▪', CYAN),
            Key::Host(_) => ('◆', GOOD),
            Key::Program(_) if node.ended.is_some() => ('×', BAD),
            Key::Program(_) if node.cpu >= 25.0 => ('◉', heat(node.cpu)),
            Key::Program(_) if node.cpu >= 1.0 || node.heat > 0.3 => ('●', BLUE),
            Key::Program(_) => ('∙', MUTED),
        };
        let marked = Some(*key) == selected;
        let style = if marked { "1;38;5;255;48;5;24" } else { style };
        taken.claim(column, row, 1);
        dots.text(column, row, &glyph.to_string(), style);
        seen.push(((*key).clone(), column, row));
        hits.push((
            Rect {
                x: column,
                y: row,
                w: 1,
                h: 1,
            },
            (*key).clone(),
        ));
    }
    let close = camera.zoom >= 2.0;
    for (key, column, row) in seen {
        let marked = Some(&key) == selected;
        let node = &world.nodes[&key];
        let quiet = matches!(&key, Key::Program(_)) && node.cpu < 1.0 && node.heat < 0.1;
        let big = node.rss_kib > 100 * 1024;
        // Programs that started many others hold the web together.
        let hub = matches!(&key, Key::Program(name)
            if world.parents.values().filter(|p| *p == name).count() >= 5);
        if matches!(key, Key::Core(_))
            || (quiet && !big && !hub && !marked && !close && world.nodes.len() > 60)
        {
            continue;
        }
        let text = label(world, &key);
        let length = text.chars().count();
        // To the right if possible, else to the left, below or above.
        let centered = column.saturating_sub(length / 2);
        let left = column.checked_sub(length);
        let places = [
            Some((column + 1, row)),
            left.map(|left| (left, row)),
            (row + 1 < rows).then_some((centered, row + 1)),
            row.checked_sub(1).map(|above| (centered, above)),
        ];
        let Some((start, row)) = places
            .into_iter()
            .flatten()
            .find(|&(start, row)| taken.claim(start, row, length))
        else {
            continue;
        };
        let style = match &key {
            _ if marked => "1;38;5;255;48;5;24",
            Key::File(_) => CYAN,
            Key::Host(_) => GOOD,
            Key::Disk => DISK,
            _ if node.ended.is_some() => BAD,
            _ if node.heat > 0.3 => BOLD,
            _ if quiet => MUTED,
            _ => TEXT,
        };
        dots.text(start, row, &text, style);
        hits.push((
            Rect {
                x: start,
                y: row,
                w: length,
                h: 1,
            },
            key.clone(),
        ));
        // Close up there is room to say more about a program.
        if camera.zoom >= 3.0 && matches!(key, Key::Program(_)) && row + 1 < rows {
            let mut more = format_memory(node.rss_kib);
            if node.cpu >= 1.0 {
                more = format!("{:.0}% · {more}", node.cpu);
            }
            if taken.claim(start, row + 1, more.chars().count()) {
                dots.text(start, row + 1, &more, MUTED);
            }
        }
    }

    // Signals are rare and important, so they carry their name.
    for ((x, y), flow) in moving.into_iter().filter(|(at, _)| inside(*at)) {
        let (column, row) = (x as usize / 2, y as usize / 4);
        match flow {
            Flow::Signal(signal) => {
                let text = format!("✦{}", signal_name(signal));
                dots.text(column, row, &text, SIGNAL);
            }
            Flow::Start if taken.claim(column, row, 1) => dots.text(column, row, "✶", START),
            _ if taken.claim(column, row, 1) => dots.text(column, row, "•", flow_style(flow)),
            _ => {}
        }
    }
    let center = project(0.5, 0.5);
    if world.layers.cpu && rows > 8 && inside(center) {
        let column = (center.0 as usize / 2).saturating_sub(1);
        dots.text(column, center.1 as usize / 4, "CPU", TITLE);
    }

    if let Some(map) = map {
        draw_map(&mut dots, map, world, shown, selected, camera);
    }
    let style = if camera.is_reset() { MUTED } else { TITLE };
    dots.blank(corner, 0, columns - corner, 1);
    dots.text(corner, 0, &zoom_text, style);
    for (area, key) in &buttons {
        let label = match key {
            '0' => " fit ",
            '+' => " + ",
            _ => " - ",
        };
        dots.text(area.x, area.y, label, "1;38;5;255;48;5;238");
    }

    Picture {
        lines: dots.lines(),
        hits,
        places,
        map,
        buttons,
    }
}

/// The zoom buttons in the top right corner, from left to right.
fn zoom_buttons(columns: usize) -> Vec<(Rect, char)> {
    let mut x = columns.saturating_sub(3 + 1 + 3 + 1 + 5);
    [('-', 3), ('+', 3), ('0', 5)]
        .into_iter()
        .map(|(key, w)| {
            let area = Rect { x, y: 0, w, h: 1 };
            x += w + 1;
            (area, key)
        })
        .collect()
}

/// The whole web in small, with a frame around what is on screen.
fn draw_map(
    dots: &mut Dots,
    map: Rect,
    world: &World,
    shown: &BTreeSet<Key>,
    selected: Option<&Key>,
    camera: &Camera,
) {
    dots.blank(map.x, map.y, map.w, map.h);
    let bar = "─".repeat(map.w - 2);
    dots.text(map.x, map.y, &format!("╭{bar}╮"), FAINT);
    for row in map.y + 1..map.y + map.h - 1 {
        dots.text(map.x, row, "│", FAINT);
        dots.text(map.x + map.w - 1, row, "│", FAINT);
    }
    dots.text(map.x, map.y + map.h - 1, &format!("╰{bar}╯"), FAINT);

    // The inside, in dots.
    let origin = (((map.x + 1) * 2) as f64, ((map.y + 1) * 4) as f64);
    let size = (((map.w - 2) * 2) as f64, ((map.h - 2) * 4) as f64);
    let at = |x: f64, y: f64| {
        (
            origin.0 + x.clamp(0.0, 1.0) * (size.0 - 1.0),
            origin.1 + y.clamp(0.0, 1.0) * (size.1 - 1.0),
        )
    };
    for (key, node) in &world.nodes {
        let style = match key {
            Key::Program(_) => MUTED,
            Key::File(_) if shown.contains(key) => CYAN,
            Key::Host(_) if shown.contains(key) => GOOD,
            _ => continue,
        };
        let (x, y) = at(node.x, node.y);
        dots.set(x, y, style, 1);
    }
    let half = 0.5 / camera.zoom;
    let (left, top) = at(camera.x - half, camera.y - half);
    let (right, bottom) = at(camera.x + half, camera.y + half);
    for (a, b) in [
        ((left, top), (right, top)),
        ((right, top), (right, bottom)),
        ((right, bottom), (left, bottom)),
        ((left, bottom), (left, top)),
    ] {
        dots.line(a, b, TITLE, 3);
    }
    if let Some(node) = selected.and_then(|key| world.nodes.get(key)) {
        let (x, y) = at(node.x, node.y);
        for (dx, dy) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
            dots.set(x + dx, y + dy, START, 4);
        }
    }
}

/// The place in the web that a cell of the overview stands for.
pub fn map_place(map: Rect, column: usize, row: usize) -> (f64, f64) {
    let along = |cell: usize, start: usize, cells: usize| {
        ((cell as f64 + 0.5 - (start + 1) as f64) / (cells - 2) as f64).clamp(0.0, 1.0)
    };
    (along(column, map.x, map.w), along(row, map.y, map.h))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::watch::events::{Census, Event, Member, Who};

    #[test]
    fn draws_every_kind_of_node_inside_the_picture() {
        let mut world = World::new(false);
        let processes = (1..200)
            .map(|pid| Member {
                pid,
                ppid: pid / 2,
                program: format!("p{pid}"),
                cpu_percent: (pid % 7) as f64,
                core: 0,
                rss_kib: 1000 * pid as u64,
                threads: 1,
                state: 'S',
                read: 0.0,
                written: 0.0,
                age: 0,
                uid: 0,
                open: true,
            })
            .collect();
        world.census(Census {
            processes,
            cores: vec![10.0; 14],
            ..Census::default()
        });
        world.event(Event::File {
            who: Who::pid(3),
            path: "/x/notes.txt".to_string(),
            write: true,
            bytes: 9,
        });
        world.event(Event::Signal {
            from: Some(Who::pid(2)),
            to: Who::pid(3),
            signal: 9,
        });
        for (columns, rows) in [(80, 18), (200, 50)] {
            let shown = visible(&world, None, 40, false);
            for _ in 0..50 {
                arrange(
                    &mut world,
                    &shown,
                    &shown,
                    columns as f64 * 2.0,
                    rows as f64 * 4.0,
                );
                world.advance(0.02);
            }
            let picture = draw(&world, &shown, None, &Camera::default(), columns, rows);
            assert_eq!(picture.lines.len(), rows);
            assert!(picture.lines.iter().all(|l| width(l) == columns));
            assert!(world
                .nodes
                .values()
                .all(|n| (0.0..=1.0).contains(&n.x) && (0.0..=1.0).contains(&n.y)));
            let text: String = picture.lines.iter().map(|l| paint(l, false)).collect();
            assert!(text.contains("notes.txt"), "{text}");
        }
    }
}
