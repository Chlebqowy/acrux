//! Git commit graph layout engine, copied 1:1 from Orbit mobile
//! (`agy-pocket/core/naron-core/src/git_graph.rs`), adapted from `lusingander/serie`
//! (`src/graph/calc.rs`, https://github.com/lusingander/serie, MIT License,
//! Copyright (c) 2024 Kyosuke Fujimoto).

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::Value;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Commit {
    pub hash: String,
    pub parents: Vec<String>,
    pub author: String,
    pub date: String,
    pub subject: String,
}

impl Commit {
    pub fn short_hash(&self) -> &str {
        self.hash.get(..7).unwrap_or(&self.hash)
    }

    pub fn is_merge(&self) -> bool {
        self.parents.len() > 1
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RefKind {
    Branch,
    RemoteBranch,
    Tag,
    Stash,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct GitRef {
    pub kind: RefKind,
    pub name: String,
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    pub status: String,
    pub path: String,
    pub old_path: Option<String>,
    pub additions: Option<u32>,
    pub deletions: Option<u32>,
}

impl FileChange {
    pub fn from_json(v: &Value) -> Option<Self> {
        let path = v["path"].as_str()?.to_owned();
        if path.is_empty() {
            return None;
        }
        Some(Self {
            status: v["status"].as_str().unwrap_or("M").to_owned(),
            path,
            old_path: v["oldPath"].as_str().filter(|s| !s.is_empty()).map(str::to_owned),
            additions: v["additions"].as_u64().map(|n| n as u32),
            deletions: v["deletions"].as_u64().map(|n| n as u32),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Edge {
    pub edge_type: EdgeType,
    pub pos_x: usize,
    pub associated_line_pos_x: usize,
}

impl Edge {
    pub fn new(edge_type: EdgeType, pos_x: usize, line_pos_x: usize) -> Self {
        Self { edge_type, pos_x, associated_line_pos_x: line_pos_x }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EdgeType {
    Vertical,
    Horizontal,
    Up,
    Down,
    Left,
    Right,
    RightTop,
    RightBottom,
    LeftTop,
    LeftBottom,
}

#[derive(Debug, Default, Clone)]
pub struct Graph {
    pub root: String,
    pub head_branch: Option<String>,
    pub head_hash: Option<String>,
    pub commits: Vec<Commit>,
    pub pos_x: Vec<usize>,
    pub edges: Vec<Vec<Edge>>,
    pub refs: Vec<Vec<GitRef>>,
    pub max_pos_x: usize,
}

impl Graph {
    pub fn compute(
        root: String,
        head_branch: Option<String>,
        head_hash: Option<String>,
        commits: Vec<Commit>,
        all_refs: Vec<GitRef>,
    ) -> Self {
        let index: HashMap<&str, usize> = commits
            .iter()
            .enumerate()
            .map(|(i, c)| (c.hash.as_str(), i))
            .collect();

        let mut children: Vec<Vec<usize>> = vec![Vec::new(); commits.len()];
        for (child_idx, commit) in commits.iter().enumerate() {
            for parent in &commit.parents {
                if let Some(&parent_idx) = index.get(parent.as_str()) {
                    children[parent_idx].push(child_idx);
                }
            }
        }

        let primary_branch = head_branch.as_deref();
        let pos_x = calc_commit_positions(&commits, &index, &children, &all_refs, primary_branch);
        let (edges, max_pos_x) = calc_edges(&pos_x, &commits, &index, &children);

        let mut refs: Vec<Vec<GitRef>> = vec![Vec::new(); commits.len()];
        for r in all_refs {
            if let Some(&row) = index.get(r.target.as_str()) {
                refs[row].push(r);
            }
        }
        for list in &mut refs {
            list.sort();
            list.dedup();
        }

        Self { root, head_branch, head_hash, commits, pos_x, edges, refs, max_pos_x }
    }

    pub fn from_json(v: &Value) -> Result<Self, String> {
        if let Some(err) = v["error"].as_str().filter(|s| !s.is_empty()) {
            return Err(err.to_owned());
        }
        let root = v["root"].as_str().unwrap_or_default().to_owned();
        let head_branch = v["headBranch"].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
        let head_hash = v["headHash"].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
        let commits: Vec<Commit> = v["commits"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| {
                let hash = c["hash"].as_str()?.to_owned();
                if hash.is_empty() {
                    return None;
                }
                let parents = c["parents"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|p| p.as_str().filter(|s| !s.is_empty()).map(str::to_owned))
                    .collect();
                Some(Commit {
                    hash,
                    parents,
                    author: c["author"].as_str().unwrap_or_default().to_owned(),
                    date: c["date"].as_str().unwrap_or_default().to_owned(),
                    subject: c["subject"].as_str().unwrap_or_default().to_owned(),
                })
            })
            .collect();
        let refs: Vec<GitRef> = v["refs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| {
                let kind = match r["kind"].as_str()? {
                    "branch" => RefKind::Branch,
                    "remote" => RefKind::RemoteBranch,
                    "tag" => RefKind::Tag,
                    "stash" => RefKind::Stash,
                    _ => return None,
                };
                let name = r["name"].as_str()?.to_owned();
                let target = r["target"].as_str()?.to_owned();
                Some(GitRef { kind, name, target })
            })
            .collect();
        Ok(Self::compute(root, head_branch, head_hash, commits, refs))
    }

    pub fn row_of(&self, hash: &str) -> Option<usize> {
        self.commits.iter().position(|c| c.hash == hash)
    }

    pub fn demo() -> (Self, Vec<(String, Vec<FileChange>)>) {
        let c = |hash: &str, parents: &[&str], author: &str, date: &str, subject: &str| Commit {
            hash: hash.into(),
            parents: parents.iter().map(|s| (*s).into()).collect(),
            author: author.into(),
            date: date.into(),
            subject: subject.into(),
        };
        let commits = vec![
            c("a1f4c92000000001", &["b82e110000000002", "c39d440000000003"], "Sam", "2026-12-23", "Merge branch 'feat/git-chart' into main"),
            c("c39d440000000003", &["d71a090000000004"], "Sam", "2026-12-23", "Paint curved lane transitions and commit ref pills"),
            c("d71a090000000004", &["e50b820000000005"], "Sam", "2026-12-22", "Add commit changed-files header wired to diff viewer"),
            c("b82e110000000002", &["e50b820000000005", "f04c730000000006"], "Alex", "2026-12-22", "Merge pull request #42 from fix/scroll-sync"),
            c("f04c730000000006", &["e50b820000000005"], "Alex", "2026-12-21", "Keep old and new diff panes aligned on hunk jumps"),
            c("e50b820000000005", &["119f020000000007"], "Sam", "2026-12-20", "Add two-pane diff viewer to Editor"),
            c("119f020000000007", &[], "Sam", "2026-12-19", "Initial project scaffold"),
        ];
        let refs = vec![
            GitRef { kind: RefKind::Branch, name: "main".into(), target: "a1f4c92000000001".into() },
            GitRef { kind: RefKind::RemoteBranch, name: "origin/main".into(), target: "b82e110000000002".into() },
            GitRef { kind: RefKind::Branch, name: "feat/git-chart".into(), target: "c39d440000000003".into() },
            GitRef { kind: RefKind::Tag, name: "v1.0.2".into(), target: "e50b820000000005".into() },
        ];
        let files = vec![
            (
                "a1f4c92000000001".into(),
                vec![
                    FileChange { status: "A".into(), path: "src/ui/git/graph.rs".into(), old_path: None, additions: Some(320), deletions: Some(0) },
                    FileChange { status: "A".into(), path: "src/ui/git/mod.rs".into(), old_path: None, additions: Some(290), deletions: Some(0) },
                    FileChange { status: "M".into(), path: "src/ui/editor/diff/mod.rs".into(), old_path: None, additions: Some(24), deletions: Some(3) },
                    FileChange { status: "M".into(), path: "src/orbit/git.rs".into(), old_path: None, additions: Some(210), deletions: Some(0) },
                ],
            ),
            (
                "c39d440000000003".into(),
                vec![
                    FileChange { status: "M".into(), path: "src/ui/git/paint.rs".into(), old_path: None, additions: Some(112), deletions: Some(14) },
                ],
            ),
        ];
        let graph = Self::compute(
            "/home/sam/projects/acrux".into(),
            Some("main".into()),
            Some("a1f4c92000000001".into()),
            commits,
            refs,
        );
        (graph, files)
    }
}

fn find_primary_branch_tip(refs: &[GitRef], primary_branch: &str) -> Option<String> {
    if primary_branch.is_empty() {
        return None;
    }
    refs.iter()
        .find(|r| r.kind == RefKind::Branch && r.name == primary_branch)
        .map(|r| r.target.clone())
}

fn primary_branch_spine(
    commits: &[Commit],
    index: &HashMap<&str, usize>,
    refs: &[GitRef],
    primary_branch: Option<&str>,
) -> HashSet<usize> {
    let mut spine = HashSet::new();
    let Some(branch) = primary_branch else { return spine };
    let Some(tip_hash) = find_primary_branch_tip(refs, branch) else { return spine };
    let mut current = index.get(tip_hash.as_str()).copied();
    while let Some(row) = current {
        if !spine.insert(row) {
            break;
        }
        current = commits[row]
            .parents
            .first()
            .and_then(|p| index.get(p.as_str()).copied());
    }
    spine
}

fn calc_commit_positions(
    commits: &[Commit],
    index: &HashMap<&str, usize>,
    children: &[Vec<usize>],
    refs: &[GitRef],
    primary_branch: Option<&str>,
) -> Vec<usize> {
    let mut pos_x_of = vec![0usize; commits.len()];
    let primary_spine = primary_branch_spine(commits, index, refs, primary_branch);
    let min_col = usize::from(!primary_spine.is_empty());
    let mut commit_line_state: Vec<Option<usize>> = vec![None; min_col];
    let mut detour_columns: HashMap<usize, usize> = HashMap::new();

    let first_parent_of = |child: usize| -> Option<usize> {
        commits[child]
            .parents
            .first()
            .and_then(|p| index.get(p.as_str()).copied())
    };
    let is_first_parent_of = |parent: usize, child: usize| first_parent_of(child) == Some(parent);

    let has_merged_tip = |merge: usize| -> bool {
        let Some(tip) = commits[merge]
            .parents
            .get(1)
            .and_then(|p| index.get(p.as_str()).copied())
        else {
            return false;
        };
        !primary_spine.contains(&tip) && matches!(children[tip].as_slice(), [child] if *child == merge)
    };

    for (pos_y, commit) in commits.iter().enumerate() {
        let row_children = &children[pos_y];

        let inherited_x = row_children
            .iter()
            .filter_map(|&child| {
                if first_parent_of(child) != Some(pos_y) {
                    return None;
                }
                let x = pos_x_of[child];
                commit_line_state[x] = None;
                Some(x)
            })
            .min();

        let pos_x = if primary_spine.contains(&pos_y) {
            0
        } else if let Some(x) = inherited_x {
            x
        } else {
            let slot = if row_children.is_empty() { None } else { Some(pos_y) };
            (min_col..commit_line_state.len())
                .find(|&x| commit_line_state[x] == slot)
                .unwrap_or(commit_line_state.len())
        };
        if pos_x == commit_line_state.len() {
            commit_line_state.push(Some(pos_y));
        } else {
            commit_line_state[pos_x] = Some(pos_y);
        }

        detour_columns.retain(|&x, &mut parent| parent != pos_y && commit_line_state[x].is_none());

        for parent_hash in commit.parents.iter().skip(1) {
            let Some(&parent) = index.get(parent_hash.as_str()) else { continue };
            let parent_children = &children[parent];
            if parent_children.first() != Some(&pos_y) {
                continue;
            }
            let mut vacant =
                (min_col..commit_line_state.len()).filter(|&x| commit_line_state[x].is_none());
            let mut clear = vacant.clone().filter(|x| !detour_columns.contains_key(x));
            if parent_children.iter().any(|&child| is_first_parent_of(parent, child)) {
                if let Some(x) = clear.next_back() {
                    detour_columns.insert(x, parent);
                }
            } else if !primary_spine.contains(&parent) {
                let can_reuse = |x: &usize| !detour_columns.get(x).copied().is_some_and(has_merged_tip);
                if let Some(x) = clear.next().or_else(|| vacant.find(can_reuse)) {
                    commit_line_state[x] = Some(parent);
                }
            }
        }

        pos_x_of[pos_y] = pos_x;
    }

    pos_x_of
}

#[derive(Debug, Clone)]
struct WrappedEdge {
    edge: Edge,
    edge_parent_row: usize,
}

impl WrappedEdge {
    fn new(edge_type: EdgeType, pos_x: usize, line_pos_x: usize, edge_parent_row: usize) -> Self {
        Self { edge: Edge::new(edge_type, pos_x, line_pos_x), edge_parent_row }
    }
}

struct MergeDetour {
    parent: (usize, usize),
    children: Vec<(usize, usize)>,
}

impl MergeDetour {
    fn top_child(&self) -> (usize, usize) {
        self.children[0]
    }
}

fn calc_edges(
    pos_x_of: &[usize],
    commits: &[Commit],
    index: &HashMap<&str, usize>,
    children: &[Vec<usize>],
) -> (Vec<Vec<Edge>>, usize) {
    let mut edges: Vec<Vec<WrappedEdge>> = vec![vec![]; commits.len()];
    let mut last_commit_y: Vec<Option<usize>> = Vec::new();
    let mut detours = Vec::new();

    for (pos_y, commit) in commits.iter().enumerate() {
        let pos_x = pos_x_of[pos_y];
        let parent = (pos_x, pos_y);
        if pos_x >= last_commit_y.len() {
            last_commit_y.resize(pos_x + 1, None);
        }

        let mut blocked_children = Vec::new();
        for &child_y in &children[pos_y] {
            let child = (pos_x_of[child_y], child_y);
            let is_first_parent = commits[child_y]
                .parents
                .first()
                .and_then(|p| index.get(p.as_str()).copied())
                == Some(pos_y);
            let line_x = if is_first_parent {
                child.0
            } else if last_commit_y[pos_x].is_some_and(|y| y > child.1) {
                blocked_children.push(child);
                continue;
            } else {
                pos_x
            };
            draw_connections(&mut edges, parent, &[child], line_x, line_x, pos_y);
        }
        last_commit_y[pos_x] = Some(pos_y);
        if !blocked_children.is_empty() {
            detours.push(MergeDetour { parent, children: blocked_children });
        }

        if commit
            .parents
            .first()
            .is_some_and(|p| !index.contains_key(p.as_str()))
        {
            edges[pos_y].push(WrappedEdge::new(EdgeType::Down, pos_x, pos_x, pos_y));
            for row in &mut edges[(pos_y + 1)..] {
                row.push(WrappedEdge::new(EdgeType::Vertical, pos_x, pos_x, pos_y));
            }
        }
    }

    let commit_width = last_commit_y.len();
    let mut max_pos_x = commit_width.saturating_sub(1);
    let mut remaining = detours.as_slice();
    while let Some(last) = remaining.last() {
        let mut start = remaining.len() - 1;
        let mut top = last.top_child().1;
        while start > 0 && remaining[start - 1].parent.1 > top {
            start -= 1;
            top = top.min(remaining[start].top_child().1);
        }
        let (rest, group) = remaining.split_at(start);
        remaining = rest;

        let columns = detour_columns(group, commit_width, pos_x_of, &edges);
        for (detour, line_x) in group.iter().zip(columns) {
            let (parent_x, parent_y) = detour.parent;
            draw_connections(&mut edges, detour.parent, &detour.children, line_x, parent_x, parent_y);
            max_pos_x = max_pos_x.max(line_x);
        }
    }

    let edges: Vec<Vec<Edge>> = edges
        .into_iter()
        .map(|es| {
            let mut es: Vec<Edge> = es.into_iter().map(|e| e.edge).collect();
            es.sort_by_key(|e| (e.associated_line_pos_x, e.pos_x, e.edge_type));
            es.dedup();
            es
        })
        .collect();

    (edges, max_pos_x)
}

fn detour_columns(
    group: &[MergeDetour],
    commit_width: usize,
    pos_x_of: &[usize],
    edges: &[Vec<WrappedEdge>],
) -> Vec<usize> {
    let mut blocked = Vec::with_capacity(group.len());
    for detour in group {
        let mut occupied = vec![false; commit_width];
        for x in occupied_columns(pos_x_of, edges, detour.parent.1, detour.top_child().1) {
            if x < commit_width {
                occupied[x] = true;
            }
        }
        blocked.push(occupied);
    }

    let assign = |order: &[usize]| {
        let mut spans: Vec<BTreeMap<usize, usize>> = vec![BTreeMap::new(); commit_width];
        let mut columns = vec![0; group.len()];
        for &i in order {
            let (parent_x, parent_y) = group[i].parent;
            let (child_x, child_y) = group[i].top_child();

            let line_x = (0..spans.len())
                .filter(|&x| x >= commit_width || !blocked[i][x])
                .filter(|&x| {
                    spans[x]
                        .range(..parent_y)
                        .next_back()
                        .is_none_or(|(_, &end)| end <= child_y)
                })
                .min_by_key(|&x| (x.abs_diff(parent_x) + x.abs_diff(child_x), x))
                .unwrap_or(spans.len());
            if line_x == spans.len() {
                spans.push(BTreeMap::new());
            }
            spans[line_x].insert(child_y, parent_y);
            columns[i] = line_x;
        }
        let rightmost = columns.iter().copied().max().unwrap();
        (rightmost, columns)
    };

    let mut order: Vec<_> = (0..group.len()).collect();
    let mut best = assign(&order);
    if group.len() > 1 {
        order.reverse();
        let reverse = assign(&order);
        if reverse.0 < best.0 {
            best = reverse;
        }
    }
    if group.len() > 2 {
        order.sort_unstable_by_key(|&i| {
            let detour = &group[i];
            (Reverse(detour.parent.1 - detour.top_child().1), i)
        });
        let longest_first = assign(&order);
        if longest_first.0 < best.0 {
            best = longest_first;
        }
    }
    best.1
}

fn occupied_columns<'a>(
    pos_x_of: &'a [usize],
    edges: &'a [Vec<WrappedEdge>],
    parent_y: usize,
    child_y: usize,
) -> impl Iterator<Item = usize> + 'a {
    let commit_columns = pos_x_of[(child_y + 1)..parent_y].iter().copied();
    let edge_columns = (child_y..=parent_y).flat_map(move |y| {
        edges[y].iter().filter_map(move |edge| {
            let overlaps = match edge.edge.edge_type {
                EdgeType::Vertical => true,
                EdgeType::Up | EdgeType::LeftBottom | EdgeType::RightBottom => y > child_y,
                EdgeType::Down | EdgeType::LeftTop | EdgeType::RightTop => y < parent_y,
                _ => false,
            };
            (overlaps && edge.edge_parent_row != parent_y).then_some(edge.edge.pos_x)
        })
    });
    commit_columns.chain(edge_columns)
}

fn draw_connections(
    edges: &mut [Vec<WrappedEdge>],
    parent: (usize, usize),
    children: &[(usize, usize)],
    line_x: usize,
    color_x: usize,
    parent_row: usize,
) {
    let mut draw_endpoint = |(x, y): (usize, usize), straight, left_corner, right_corner| {
        if line_x == x {
            edges[y].push(WrappedEdge::new(straight, x, color_x, parent_row));
            return;
        }
        let (side, corner) = if line_x < x {
            (EdgeType::Left, left_corner)
        } else {
            (EdgeType::Right, right_corner)
        };
        edges[y].push(WrappedEdge::new(side, x, color_x, parent_row));
        for col in (x.min(line_x) + 1)..x.max(line_x) {
            edges[y].push(WrappedEdge::new(EdgeType::Horizontal, col, color_x, parent_row));
        }
        edges[y].push(WrappedEdge::new(corner, line_x, color_x, parent_row));
    };

    draw_endpoint(parent, EdgeType::Up, EdgeType::LeftBottom, EdgeType::RightBottom);
    for &child in children {
        draw_endpoint(child, EdgeType::Down, EdgeType::LeftTop, EdgeType::RightTop);
    }

    let top_y = children[0].1;
    for row_edges in &mut edges[(top_y + 1)..parent.1] {
        row_edges.push(WrappedEdge::new(EdgeType::Vertical, line_x, color_x, parent_row));
    }
}
