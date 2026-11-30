//! Context menus, and the secondary button's clicks that open them.
//!
//! A context click is a press and release of the secondary (right) button on
//! one element. On a list or tree row that is not selected, it selects the
//! row first, so a menu acts on what was clicked, as in a file manager.
//!
//! `open_menu` opens a `menu-popup` of `menu-item`s at a point, in the layer
//! popups open in, moved back inside the screen once its size is known, with
//! `menu-separator` lines between groups. A checked item matches `:checked`
//! and shows a tick (`menu-check`); a disabled one matches `:disabled` and
//! cannot be chosen. A shortcut that does the same shows at the right
//! (`menu-shortcut`). The menu closes on a choice, Escape or a press
//! elsewhere, and the choice comes back through `menu_choice`, asked by the
//! element the menu was opened for.
//!
//! An item with items of its own ([`MenuItem::submenu`]) shows an arrow
//! (`menu-arrow`) and opens them in a `menu-popup` with `submenu` beside it
//! when pointed at or clicked, the menu staying open behind; pointing at
//! another of the menu's items closes it. A choice from it comes back
//! through `menu_sub_choice`.
//!
//! An item may show an icon before its name ([`MenuItem::icon`]), coloured by
//! a class of its own. A submenu of swatches ([`MenuItem::swatches`]) shows
//! its items in one row of icons alone (`menu-swatches`, each a `menu-swatch`),
//! their names as tooltips, the checked one ringed: a pick of colours.

use taffy::{LengthPercentageAuto, Position};

use crate::{
    Color, NodeId, Style, Ui,
    controls::Control,
    style::Overflow,
    tree::{Element, Kind, Text},
};

/// How far a menu keeps from the screen's edges.
const MARGIN: f32 = 4.0;
/// How far a submenu stands from its menu, and above its item: the menu's padding.
const SUBMENU_GAP: f32 = 4.0;

/// One line of a menu.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuItem {
    pub label: String,
    pub checked: bool,
    pub enabled: bool,
    /// Keys that do the same, shown at the right, such as "Ctrl+D".
    pub shortcut: String,
    /// A line between groups, rather than something to choose.
    pub separator: bool,
    /// Items of its own, opened beside it; none for an item to choose.
    pub items: Vec<MenuItem>,
    /// An icon shown before the name, with a class of its own and a colour
    /// of its own; none when empty.
    pub icon: String,
    pub icon_class: String,
    pub icon_color: Option<Color>,
    /// Its items shown as a row of icons alone, their names as tooltips.
    pub swatches: bool,
}

impl MenuItem {
    pub fn new(label: &str) -> Self {
        Self {
            label: label.to_string(),
            checked: false,
            enabled: true,
            shortcut: String::new(),
            separator: false,
            items: Vec::new(),
            icon: String::new(),
            icon_class: String::new(),
            icon_color: None,
            swatches: false,
        }
    }

    /// An item that opens `items` beside it rather than being chosen.
    pub fn submenu(label: &str, items: Vec<MenuItem>) -> Self {
        Self { items, ..Self::new(label) }
    }

    pub fn separator() -> Self {
        Self { separator: true, ..Self::new("") }
    }

    pub fn checked(self, checked: bool) -> Self {
        Self { checked, ..self }
    }

    pub fn enabled(self, enabled: bool) -> Self {
        Self { enabled, ..self }
    }

    pub fn shortcut(self, keys: &str) -> Self {
        Self { shortcut: keys.to_string(), ..self }
    }

    /// Shows `icon` before the name, with `class` when it is not empty and
    /// in `color` when given: a menu opens outside the sheets of what it is
    /// for, so a colour from those sheets is given here.
    pub fn icon(self, icon: &str, class: &str, color: Option<Color>) -> Self {
        Self { icon: icon.to_string(), icon_class: class.to_string(), icon_color: color, ..self }
    }

    /// Shows a submenu's items as a row of their icons alone, as swatches to pick from.
    pub fn swatches(self) -> Self {
        Self { swatches: true, ..self }
    }
}

impl Ui {
    /// Opens a menu of `items` with its top left at `at`, in logical pixels,
    /// closing any popup already open. `owner` is what the menu is for:
    /// [`menu_choice`](Self::menu_choice) asks by it, and removing it closes
    /// the menu.
    pub fn open_menu(&mut self, owner: NodeId, at: (f32, f32), items: &[MenuItem]) {
        self.close_popup();
        let popup = self.menu_popup(owner, at, items, None);
        self.menu_items = items.to_vec();
        self.open_popup = Some((owner.0, popup.0));
        self.placing_menu = Some((popup.0, at.1));
    }

    /// A popup of `items` at `at`, those of item `parent`'s submenu when given.
    fn menu_popup(&mut self, owner: NodeId, at: (f32, f32), items: &[MenuItem], parent: Option<usize>) -> NodeId {
        // On the screen the pointer is on, as a menu from a tab in a desktop window opens in it.
        let layer = self.popup_layer_here();
        let swatches = parent.and_then(|at| self.menu_items.get(at)).is_some_and(|item| item.swatches);
        let mut style = if swatches { Style::row() } else { Style::column() };
        style.layout.position = Position::Absolute;
        style.layout.inset.left = LengthPercentageAuto::length(at.0);
        style.layout.inset.top = LengthPercentageAuto::length(at.1);
        let popup = self.panel(layer, style);
        self.add_class(popup, "menu-popup");
        if parent.is_some() {
            self.add_class(popup, "submenu");
        }
        if swatches {
            self.add_class(popup, "menu-swatches");
        }
        // It lives in the top layer, so it takes its owner's text rather than the screen's.
        if let Some(text) = self.text_style(owner) {
            self.set_text_style(popup, text);
        }
        for (index, item) in items.iter().enumerate() {
            if item.separator {
                let line = self.panel(popup, Style::default());
                self.add_class(line, "menu-separator");
                continue;
            }
            let control = match parent {
                Some(parent) => Control::SubmenuItem { owner: owner.0, parent, index },
                None if !item.items.is_empty() => Control::MenuParent { index },
                None => Control::MenuItem { owner: owner.0, index },
            };
            let row = Element { control: Some(control), ..Element::new(Kind::Panel, Style::row()) };
            let row = self.add(popup, row);
            self.add_class(row, "menu-item");
            self.set_checked(row, item.checked);
            self.set_enabled(row, item.enabled);
            if swatches {
                self.add_class(row, "menu-swatch");
                self.set_tooltip(row, &item.label, None);
                self.menu_icon(row, item);
                continue;
            }
            let tick = self.icon(row, if item.checked { "check" } else { "" });
            self.add_class(tick, "menu-check");
            if !item.icon.is_empty() {
                let icon = self.menu_icon(row, item);
                self.add_class(icon, "menu-icon");
            }
            self.add(
                row,
                Element { text: Some(Text::new(&item.label)), ..Element::new(Kind::Label, Style::default()) },
            );
            if !item.shortcut.is_empty() {
                let keys =
                    Element { text: Some(Text::new(&item.shortcut)), ..Element::new(Kind::Label, Style::default()) };
                let keys = self.add(row, keys);
                self.add_class(keys, "menu-shortcut");
            }
            if parent.is_none() && !item.items.is_empty() {
                let arrow = self.icon(row, "chevron-right");
                self.add_class(arrow, "menu-arrow");
            }
        }
        popup
    }

    /// An item's icon in `row`, with its class and colour.
    fn menu_icon(&mut self, row: NodeId, item: &MenuItem) -> NodeId {
        let icon = self.icon(row, &item.icon);
        if !item.icon_class.is_empty() {
            self.add_class(icon, &item.icon_class);
        }
        if let Some(Color { r, g, b, a }) = item.icon_color {
            self.set_inline_property(icon, "color", &format!("#{r:02x}{g:02x}{b:02x}{a:02x}"));
        }
        icon
    }

    /// Opens the submenu of item `index` of the open menu beside its row.
    pub(crate) fn open_submenu(&mut self, row: taffy::NodeId, index: usize) {
        if self.open_submenu.is_some_and(|(open, _, _)| open == row) {
            return;
        }
        self.close_submenu();
        let Some((owner, _)) = self.open_popup else { return };
        let Some(items) = self.menu_items.get(index).map(|item| item.items.clone()) else { return };
        if items.is_empty()
            || self.element(NodeId(row)).is_some_and(|e| e.states.contains(crate::selector::States::DISABLED))
        {
            return;
        }
        let [x, y, width, _] = self.rect(NodeId(row));
        // Level with its row, the popup's padding above its first item.
        let popup = self.menu_popup(NodeId(owner), (x + width + SUBMENU_GAP, y - SUBMENU_GAP), &items, Some(index));
        self.open_submenu = Some((row, popup.0, true));
    }

    /// Closes the submenu open beside the menu, if one is.
    pub(crate) fn close_submenu(&mut self) {
        if let Some((_, popup, _)) = self.open_submenu.take() {
            self.remove(NodeId(popup));
        }
    }

    /// Opens a submenu as its item is pointed at, and closes it as another
    /// of the menu's items is.
    pub(crate) fn hover_menu(&mut self) {
        let Some((_, popup)) = self.open_popup else { return };
        if self.menu_items.iter().all(|item| item.items.is_empty()) {
            return;
        }
        let path: Vec<taffy::NodeId> = self.pointer_hovered_path();
        if !path.contains(&popup) {
            return;
        }
        let parent = path.iter().find_map(|&node| match self.element(NodeId(node)).and_then(|e| e.control.as_ref()) {
            Some(Control::MenuParent { index }) => Some((node, *index)),
            _ => None,
        });
        match parent {
            Some((row, index)) => self.open_submenu(row, index),
            // Over another item, not the gaps between them.
            None if path.iter().any(|&node| self.has_class(NodeId(node), "menu-item")) => self.close_submenu(),
            None => {}
        }
    }

    /// Keeps a submenu opened since the last layout on screen: beside its
    /// item on the left when it has no room on the right, and as low as the
    /// screen lets it. Returns whether it moved.
    pub(crate) fn place_submenu(&mut self) -> bool {
        let Some((row, popup, true)) = self.open_submenu else { return false };
        self.open_submenu = Some((row, popup, false));
        let [x, y, width, height] = self.rect(NodeId(popup));
        let (screen_width, screen_height) = self.screen_size_of(NodeId(popup));
        // On the left, its right edge against the menu's left.
        let menu_left = self.open_popup.map_or(self.rect(NodeId(row))[0], |(_, menu)| self.rect(NodeId(menu))[0]);
        let left = if x + width + MARGIN <= screen_width { x } else { (menu_left - width).max(MARGIN) };
        let top = y.min(screen_height - height - MARGIN).max(MARGIN);
        if (left, top) == (x, y) {
            return false;
        }
        let mut style = self.element(NodeId(popup)).map(|e| e.base.clone()).unwrap_or_default();
        style.layout.inset.left = LengthPercentageAuto::length(left);
        style.layout.inset.top = LengthPercentageAuto::length(top);
        self.set_style(NodeId(popup), style);
        true
    }

    /// Whether the menu opened for `owner` is still open.
    pub fn is_menu_open(&self, owner: NodeId) -> bool {
        self.open_popup.is_some_and(|(open, _)| open == owner.0)
    }

    /// The index of the item chosen from the menu opened for `owner`, since
    /// the last frame.
    pub fn menu_choice(&self, owner: NodeId) -> Option<usize> {
        self.menu_choices.iter().find(|(open, _, sub)| *open == owner.0 && sub.is_none()).map(|&(_, index, _)| index)
    }

    /// The item chosen from a submenu of the menu opened for `owner`, since
    /// the last frame: the menu's item it is under, and its place in that
    /// item's items.
    pub fn menu_sub_choice(&self, owner: NodeId) -> Option<(usize, usize)> {
        self.menu_choices
            .iter()
            .find(|(open, _, _)| *open == owner.0)
            .and_then(|&(_, parent, sub)| Some((parent, sub?)))
    }

    /// An item was chosen: noted for its owner, and the menu closes.
    pub(crate) fn choose_menu_item(&mut self, owner: taffy::NodeId, index: usize, sub: Option<usize>) {
        self.menu_choices.push((owner, index, sub));
        self.close_popup();
    }

    /// Moves a popup opened since the last layout back inside the screen, now
    /// its size is known: a menu or a dropdown's list goes left at the right
    /// edge, and above the pointer or the dropdown when it has no room below,
    /// or else as low as the screen lets it; one taller than the screen is
    /// kept to it and scrolls. Returns whether it changed, which then needs
    /// laying out again.
    pub(crate) fn place_menu(&mut self) -> bool {
        let Some((popup, above)) = self.placing_menu.take() else { return false };
        if self.open_popup.map(|(_, open)| open) != Some(popup) {
            return false;
        }
        let popup = NodeId(popup);
        let [x, y, width, height] = self.rect(popup);
        let (screen_width, screen_height) = self.screen_size_of(popup);
        let left = x.min(screen_width - width - MARGIN).max(MARGIN);
        let room = screen_height - 2.0 * MARGIN;
        let top = if y + height + MARGIN <= screen_height {
            y
        } else if above - height >= MARGIN {
            above - height
        } else {
            (screen_height - height - MARGIN).max(MARGIN)
        };
        if (left, top) == (x, y) && height <= room {
            return false;
        }
        let mut style = self.element(popup).map(|e| e.base.clone()).unwrap_or_default();
        style.layout.inset.left = LengthPercentageAuto::length(left);
        style.layout.inset.top = LengthPercentageAuto::length(top);
        // One with more items than the screen has room for keeps to the screen, and the wheel moves through it.
        if height > room {
            style.overflow = Overflow::Scroll;
            style.layout.max_size.height = LengthPercentageAuto::length(room);
        }
        self.set_style(popup, style);
        true
    }
}
