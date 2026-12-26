//! Which mods leave their own group so that every rule can hold, as few as can be.
//!
//! Two mods clash when one must load before the other and its group comes later. Clashing carries
//! over along a chain, so the mods are partly ordered by it and the largest set without a clash
//! is found exactly: what a smallest cut takes of a flow through the clashing pairs is the rest.

use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Own {
    pub group: usize,
    pub never_later: bool,
    /// Put there by hand: it moves only where nothing else can.
    pub chosen: bool,
}

impl Own {
    pub fn plain(group: usize) -> Self {
        Self {
            group,
            never_later: false,
            chosen: false,
        }
    }
}

/// `order` is one that holds every rule of `after`, which gives what loads after each mod.
pub(super) fn groups(own: &[Own], after: &[Vec<usize>], order: &[usize]) -> Vec<usize> {
    let mut group: Vec<usize> = own.iter().map(|o| o.group).collect();
    // Nothing that loads before one never later can stay below it.
    let mut ceiling = vec![usize::MAX; own.len()];
    for &m in order.iter().rev() {
        let later = after[m].iter().map(|&l| ceiling[l]).min();
        group[m] = group[m].min(later.unwrap_or(usize::MAX));
        ceiling[m] = match own[m].never_later {
            true => group[m],
            false => later.unwrap_or(usize::MAX),
        };
    }
    let leaves = leaving(own, &group, &clashes(&group, after, order));

    let mut least = vec![0; own.len()];
    for &m in order {
        let mut reached = group[m];
        if leaves[m] {
            group[m] = reached.max(least[m]);
            reached = least[m];
        }
        for &later in &after[m] {
            least[later] = least[later].max(reached);
        }
    }
    for &m in order.iter().rev() {
        let earliest = after[m].iter().map(|&later| group[later]).min();
        group[m] = group[m].min(earliest.unwrap_or(usize::MAX));
    }
    group
}

/// For each mod, those that must load after it though their group comes first.
fn clashes(group: &[usize], after: &[Vec<usize>], order: &[usize]) -> Vec<Vec<usize>> {
    let words = group.len().div_ceil(64);
    let mut reached = vec![0u64; words * group.len()];
    let mut lowest = group.to_vec();
    let mut found = vec![Vec::new(); group.len()];
    for &m in order.iter().rev() {
        for &later in &after[m] {
            lowest[m] = lowest[m].min(lowest[later]);
            for word in 0..words {
                reached[m * words + word] |= reached[later * words + word];
            }
            reached[m * words + later / 64] |= 1 << (later % 64);
        }
        if lowest[m] < group[m] {
            let here = &reached[m * words..(m + 1) * words];
            let is_reached = |l: &usize| here[l / 64] >> (l % 64) & 1 == 1;
            let clashing = (0..group.len()).filter(|&l| group[l] < group[m]);
            found[m] = clashing.filter(is_reached).collect();
        }
    }
    found
}

/// Where as many would stay either way, the one that loads first leaves.
fn leaving(own: &[Own], group: &[usize], clashes: &[Vec<usize>]) -> Vec<bool> {
    let count = own.len();
    let weight = |m: usize| match own[m].chosen && group[m] == own[m].group {
        true => count + 1,
        false => 1,
    };
    let mut first_left: Vec<usize> = (0..count).map(weight).collect();
    let mut then_left = first_left.clone();
    let mut flow: Vec<Vec<(usize, usize)>> = vec![Vec::new(); count];
    let firsts: Vec<usize> = (0..count).filter(|&m| !clashes[m].is_empty()).collect();
    loop {
        // From each first with weight left, over any clash, and back over what already flows.
        let mut first_from = vec![None; count];
        let mut then_from = vec![None; count];
        let mut waiting = VecDeque::new();
        for &m in firsts.iter().filter(|&&m| first_left[m] > 0) {
            first_from[m] = Some(m);
            waiting.push_back(m);
        }
        let mut end = None;
        'search: while let Some(first) = waiting.pop_front() {
            for &then in &clashes[first] {
                if then_from[then].is_some() {
                    continue;
                }
                then_from[then] = Some(first);
                if then_left[then] > 0 {
                    end = Some(then);
                    break 'search;
                }
                for &(back, _) in flow[then].iter().filter(|(_, much)| *much > 0) {
                    if first_from[back].is_none() {
                        first_from[back] = Some(then);
                        waiting.push_back(back);
                    }
                }
            }
        }
        let Some(end) = end else {
            let leaves = |m: usize| match first_from[m] {
                Some(_) => then_from[m].is_some(),
                None => !clashes[m].is_empty() || then_from[m].is_some(),
            };
            return (0..count).map(leaves).collect();
        };
        let mut path = Vec::new();
        let mut then = end;
        let start = loop {
            let first = then_from[then].expect("reached");
            path.push((first, then));
            match first_from[first] {
                Some(m) if m == first => break first,
                Some(back) => then = back,
                None => unreachable!("a first on the path was reached"),
            }
        };
        let back = path.windows(2).map(|pair| {
            let ((first, _), (_, then)) = (pair[0], pair[1]);
            let held = flow[then].iter().find(|(m, _)| *m == first);
            held.map_or(0, |(_, much)| *much)
        });
        let much = back.chain([first_left[start], then_left[end]]).min();
        let much = much.expect("never empty");
        for pair in path.windows(2) {
            let ((first, _), (_, then)) = (pair[0], pair[1]);
            let held = flow[then].iter_mut().find(|(m, _)| *m == first);
            held.expect("it flows").1 -= much;
        }
        for &(first, then) in &path {
            match flow[then].iter_mut().find(|(m, _)| *m == first) {
                Some((_, held)) => *held += much,
                None => flow[then].push((first, much)),
            }
        }
        first_left[start] -= much;
        then_left[end] -= much;
    }
}
