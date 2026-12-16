//! What a dock restore loses, and how Lace gets it back.
//!
//! Two things go missing when a panel leaves the dock or a layout is read back
//! with `DockArea::load`:
//!
//! - **How to take a panel out of the dock.** `DockArea::remove_panel` wants
//!   the concrete `Entity<P>`, which a panel rebuilt by the `PanelRegistry`
//!   only has inside the host's builder. [`track`] records a remover there,
//!   keyed by `PanelId`, so [`crate::sidebar::Sidebars::adopt`] and
//!   [`crate::floating::FloatingLayer::adopt`] can offer restored panels for
//!   pinning and floating without knowing their types.
//! - **Which group a panel came from.** A `NodeId` is minted per run and
//!   cannot be rebuilt from a number, so a saved layout names the group by
//!   where it sits instead: a [`DockSpot`] is the region, the child index at
//!   each split on the way down, and the tab index.

use std::{cell::RefCell, collections::HashMap, rc::Rc, sync::Arc};

use gpui_kit::base::dock::{
    DockArea, DockPlacement, InsertTarget, NodeId, PaneNode, PaneRef, PaneTree,
    Panel as BasePanel, PanelId, PanelView,
};
use gpui_kit::gpui::{Context, Entity, Window};

use crate::edge_bands::BandEdge;

/// Takes one panel out of the dock.
pub(crate) type Remover = Rc<dyn Fn(&mut DockArea, &mut Window, &mut Context<DockArea>)>;

struct Tracked {
    remove: Remover,
    alive: Rc<dyn Fn() -> bool>,
}

thread_local! {
    // GPUI runs on one thread, and a remover is needed where no `App` is at
    // hand (inside a `PanelView` constructor), so this is thread-local rather
    // than a gpui global.
    static REMOVERS: RefCell<HashMap<PanelId, Tracked>> = RefCell::new(HashMap::new());
}

/// Build the remover for `panel`, and remember it under its `PanelId`.
pub(crate) fn remover<P: BasePanel>(panel: &Entity<P>) -> Remover {
    let weak = panel.downgrade();
    let remove: Remover = Rc::new({
        let weak = weak.clone();
        move |area, window, cx| {
            if let Some(panel) = weak.upgrade() {
                area.remove_panel(panel, window, cx);
            }
        }
    });
    let alive: Rc<dyn Fn() -> bool> = Rc::new(move || weak.upgrade().is_some());
    REMOVERS.with(|map| {
        let mut map = map.borrow_mut();
        // Panels come and go with every load; drop the dead ones here so the
        // map holds only what can still be removed.
        map.retain(|_, tracked| (tracked.alive)());
        map.insert(
            PanelId::from(panel.entity_id()),
            Tracked {
                remove: remove.clone(),
                alive,
            },
        );
    });
    remove
}

/// Let Lace take `panel` out of the dock later, by id alone.
///
/// Call it where a panel is built, above all in a `PanelRegistry` builder: a
/// panel `DockArea::load` rebuilt can then be adopted for pinning and floating
/// after the load. Holds the panel weakly.
pub fn track<P: BasePanel>(panel: &Entity<P>) {
    remover(panel);
}

/// The remover [`track`] recorded for `panel`, if the panel still lives.
pub(crate) fn tracked(panel: PanelId) -> Option<Remover> {
    REMOVERS.with(|map| {
        map.borrow()
            .get(&panel)
            .filter(|tracked| (tracked.alive)())
            .map(|tracked| tracked.remove.clone())
    })
}

/// Every panel in the dock, each with its view: what an adopt walks.
pub(crate) fn dock_panels(area: &DockArea) -> Vec<(PanelId, Arc<dyn PanelView>)> {
    PLACEMENTS
        .into_iter()
        .filter_map(|placement| area.layout(placement))
        .flat_map(|tree| tree.panels().collect::<Vec<_>>())
        .filter_map(|id| Some((id, area.panel(id)?.clone())))
        .collect()
}

pub(crate) const PLACEMENTS: [DockPlacement; 4] = [
    DockPlacement::Center,
    DockPlacement::Left,
    DockPlacement::Right,
    DockPlacement::Bottom,
];

/// Where a panel sat in the dock, in terms that survive a restart.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DockSpot {
    pub placement: DockPlacement,
    /// Full-width band when this spot belongs to a wrapped dock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub band: Option<BandEdge>,
    /// The child index taken at each split from the region's root down to
    /// the panel's group.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<usize>,
    /// The panel's index among its group's tabs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tab: Option<usize>,
}

impl DockSpot {
    /// Where `panel` is now, or `None` when the dock does not hold it.
    pub fn of(area: &DockArea, panel: PanelId) -> Option<Self> {
        PLACEMENTS.into_iter().find_map(|placement| {
            let tree = area.layout(placement)?;
            let node = tree.find_panel_node(panel)?;
            let path = group_path(tree, node)?;
            let tab = tree.find_node(node).and_then(|node| match node.kind() {
                PaneRef::Tabs { panels, .. } => panels.iter().position(|p| *p == panel),
                PaneRef::Split { .. } => None,
            });
            Some(Self {
                placement,
                band: None,
                path,
                tab,
            })
        })
    }

    /// The group this spot names in `area` now: the one at the path, or as
    /// near to it as the current layout allows.
    pub fn group(&self, area: &DockArea) -> Option<NodeId> {
        resolve_group(area.layout(self.placement)?, &self.path)
    }
}

/// The child indices from `tree`'s root down to `node`.
pub fn group_path(tree: &PaneTree, node: NodeId) -> Option<Vec<usize>> {
    fn search(at: &PaneNode, node: NodeId, path: &mut Vec<usize>) -> bool {
        if at.id() == node {
            return true;
        }
        if let PaneRef::Split { children, .. } = at.kind() {
            for (ix, child) in children.iter().enumerate() {
                path.push(ix);
                if search(child, node, path) {
                    return true;
                }
                path.pop();
            }
        }
        false
    }
    let mut path = Vec::new();
    search(tree.root(), node, &mut path).then_some(path)
}

/// The group at `path` in `tree`. Where the layout has changed, the walk
/// stops at the last split that still exists, takes the nearest child, and
/// settles on the first group below it.
pub fn resolve_group(tree: &PaneTree, path: &[usize]) -> Option<NodeId> {
    let mut at = tree.root();
    for &ix in path {
        match at.kind() {
            PaneRef::Split { children, .. } if !children.is_empty() => {
                at = &children[ix.min(children.len() - 1)];
            }
            _ => break,
        }
    }
    first_group(at)
}

fn first_group(node: &PaneNode) -> Option<NodeId> {
    match node.kind() {
        PaneRef::Tabs { .. } => Some(node.id()),
        PaneRef::Split { children, .. } => children.iter().find_map(first_group),
    }
}

/// Put `view` back into the dock: into `node` when that group still exists,
/// else into the group `spot` names, else into its region's first group.
/// `fallback` is the region when there is no spot.
pub(crate) fn put_back(
    area: &mut DockArea,
    view: Arc<dyn PanelView>,
    node: Option<NodeId>,
    spot: Option<&DockSpot>,
    fallback: DockPlacement,
    window: &mut Window,
    cx: &mut Context<DockArea>,
) {
    let id = view.panel_id(cx);
    let placement = spot.map_or(fallback, |spot| spot.placement);
    area.add_panel_view(view, placement, None, window, cx);
    if placement != DockPlacement::Center && !area.is_dock_open(placement) {
        area.toggle_dock(placement, window, cx);
    }
    let Some(tree) = area.layout(placement) else {
        return;
    };
    let home = node
        .filter(|node| tree.node_ids().contains(node))
        .or_else(|| spot.and_then(|spot| resolve_group(tree, &spot.path)));
    let landed = tree.find_panel_node(id);
    if let Some(home) = home {
        let tabs = tree.find_node(home).map_or(0, |node| match node.kind() {
            PaneRef::Tabs { panels, .. } => panels.iter().filter(|p| **p != id).count(),
            PaneRef::Split { .. } => 0,
        });
        let ix = spot.and_then(|spot| spot.tab).map(|tab| tab.min(tabs));
        if landed != Some(home) || ix.is_some() {
            let target = InsertTarget::Tabs {
                node: home,
                ix,
                activate: true,
            };
            area.move_panel(id, target, window, cx);
        }
    }
    area.select_panel(id, window, cx);
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::base::dock::RootKind;
    use gpui_kit::base::Placement;

    /// Panel 1 alone on the left; panels 2 and 3 stacked on the right.
    fn tree() -> (PaneTree, [NodeId; 3]) {
        let mut tree = PaneTree::new(RootKind::Split);
        let root = tree.root().id();
        tree.insert_panel(
            PanelId::from_u64(1),
            InsertTarget::Split { node: root, placement: Placement::Right, size: None },
        );
        let one = tree.find_panel_node(PanelId::from_u64(1)).unwrap();
        tree.split(one, PanelId::from_u64(2), Placement::Right, None);
        let two = tree.find_panel_node(PanelId::from_u64(2)).unwrap();
        tree.split(two, PanelId::from_u64(3), Placement::Bottom, None);
        let three = tree.find_panel_node(PanelId::from_u64(3)).unwrap();
        (tree, [one, two, three])
    }

    #[test]
    fn a_group_is_found_again_by_its_path() {
        let (tree, groups) = tree();
        for group in groups {
            let path = group_path(&tree, group).unwrap();
            assert_eq!(resolve_group(&tree, &path), Some(group), "{path:?}");
        }
        assert_ne!(group_path(&tree, groups[1]), group_path(&tree, groups[2]));
    }

    #[test]
    fn a_path_into_a_changed_layout_lands_on_the_nearest_group() {
        let (tree, groups) = tree();
        let deep = group_path(&tree, groups[2]).unwrap();
        // One index past the end at every level still lands somewhere real.
        let wild: Vec<usize> = deep.iter().map(|ix| ix + 5).collect();
        assert!(resolve_group(&tree, &wild).is_some());
        // A path deeper than the tree stops at the group it reaches.
        let mut deeper = group_path(&tree, groups[0]).unwrap();
        deeper.extend([3, 1]);
        assert_eq!(resolve_group(&tree, &deeper), Some(groups[0]));
        // No path at all: the region's first group.
        assert_eq!(resolve_group(&tree, &[]), Some(groups[0]));
    }

    #[test]
    fn a_dock_spot_round_trips_and_reads_hand_written_files() {
        let spot = DockSpot {
            placement: DockPlacement::Center,
            band: Some(BandEdge::Top),
            path: vec![1, 0],
            tab: Some(2),
        };
        let json = serde_json::to_string(&spot).unwrap();
        assert_eq!(serde_json::from_str::<DockSpot>(&json).unwrap(), spot);
        let bare: DockSpot = serde_json::from_str(r#"{"placement":"center"}"#).unwrap();
        assert_eq!(bare.band, None);
        assert_eq!(bare.path, Vec::<usize>::new());
        assert_eq!(bare.tab, None);
    }
}
