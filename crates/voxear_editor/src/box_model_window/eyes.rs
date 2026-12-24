//! The Box Maker's Eyes: whether they are found, and those given by hand,
//! which start from the ones found.

use voxear_render::ModelEye;
use voxear_ui::{NodeId, Ui};

use super::{BoxModelWindow, Control, text, tip, toggle, vector_below};
use crate::{biome_inspector::number_row, collection, inspector::number};

/// How wide an eye added where none was found starts, in metres.
const SIZE: f32 = 0.05;

/// The rows of the Eyes section that change its list.
#[derive(Default)]
pub(super) struct EyeButtons {
    add: Option<NodeId>,
    remove: Vec<NodeId>,
}

impl BoxModelWindow {
    pub(super) fn show_eyes(&mut self, ui: &mut Ui, rows: NodeId) {
        let given = self.settings.eyes.clone();
        if given.is_empty() {
            let find = toggle(ui, rows, "Find Eyes", self.settings.find_eyes);
            ui.set_name(find, "box-make-find-eyes");
            tip(ui, find, "Eyes painted on the head, so their cubes stay dark. None where it is not sure");
            self.controls.push((find, Control::FindEyes));
            text(ui, rows, "Found", &self.found_eyes.len().to_string());
        }
        let from_found = given.is_empty() && !self.found_eyes.is_empty();
        let label = if from_found { "Change Those Found" } else { "Add an Eye" };
        let list = collection::collection(ui, rows, given.len(), true, Some(label));
        ui.set_reorderable(list.items, false);
        ui.set_text(list.empty, "None given");
        self.eye_buttons = EyeButtons { add: list.add, remove: Vec::new() };
        if let Some(add) = list.add {
            ui.set_name(add, "box-make-add-eye");
            ui.set_tooltip(add, "Where an eye is on the model. A second starts opposite the first", None);
        }
        for (at, eye) in given.iter().enumerate() {
            let shown = collection::fixed_item(ui, list.items, at);
            self.eye_buttons.remove.extend(shown.remove);
            let (_, position) = vector_below(ui, shown.body, "Position");
            position.iter().zip(eye.at).for_each(|(field, value)| ui.set_text(*field, &number(value)));
            ui.set_name(position[0], &format!("box-make-eye-{at}"));
            if let Some(row) = ui.parent(position[0]) {
                ui.set_tooltip(row, "In metres, with the model at rest", None);
            }
            self.controls.push((position[0], Control::EyePosition(at, position)));
            let size = number_row(ui, shown.body, "Size", "", eye.size);
            ui.set_name(size, &format!("box-make-eye-size-{at}"));
            tip(ui, size, "How wide it is, in metres");
            self.controls.push((size, Control::EyeSize(at)));
        }
    }

    /// Adds or takes away an eye where a button of the section was clicked.
    pub(super) fn follow_eye_buttons(&mut self, ui: &Ui) {
        if self.eye_buttons.add.is_some_and(|add| ui.clicked(add)) {
            self.add_eye();
            self.stale = true;
        }
        if let Some(at) = self.eye_buttons.remove.iter().position(|button| ui.clicked(*button)) {
            self.settings.eyes.remove(at);
            self.stale = true;
        }
    }

    fn add_eye(&mut self) {
        let eyes = &mut self.settings.eyes;
        if eyes.is_empty() && !self.found_eyes.is_empty() {
            *eyes = self.found_eyes.clone();
            return;
        }
        let opposite = |eye: &ModelEye| ModelEye { at: [-eye.at[0], eye.at[1], eye.at[2]], size: eye.size };
        eyes.push(eyes.last().map_or(ModelEye { size: SIZE, ..ModelEye::default() }, opposite));
    }

    /// Takes the eyes found for the box model at `path`, once it is made.
    pub fn found(&mut self, path: &str, eyes: &[ModelEye]) {
        if self.path == path && self.settings.eyes.is_empty() {
            self.found_eyes = eyes.to_vec();
            self.stale = true;
        }
    }
}
