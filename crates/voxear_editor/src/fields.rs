//! Script fields in the Inspector: the values a scene sets on a behaviour,
//! each found by a path from its field (a list's item, a `[Serializable]`
//! table's field), typed by the scripts' description (`script_types`), and
//! read and written as the scene's TOML. A value the scene does not set
//! reads as the script starts it; writing one sets the whole field for the
//! scene, as it is now, with that value changed.
//!
//! A `Bone` field shows its Obj, then a row under it for the bone, one of
//! the bones of the model the Obj draws. A clip field shows and picks its
//! clip as the Animator's does.

use std::sync::Arc;

use voxear_assets::AssetKind;
use voxear_core::math::{EulerRot, Quat};
use voxear_ecs::{Entity, World};
use voxear_engine::{
    EditBehaviours, Game,
    animation::{ACTION_PART, MARK_PART, STATE_PART},
    audio::AudioSource,
    physics::{CharacterController, Collider, Joint, Rigidbody, Vehicle, Wheel},
    physics2d::{Collider2D, Rigidbody2D},
    script_types::{FieldKind, ScriptTypes, nice_name, same_field},
};
use voxear_scene::{BehaviourSpec, Behaviours, Destroying, EditorOnly, Name};

use crate::props::{Value, specs};

/// One step into a field's value: a table's field, or a list's item.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    Key(String),
    Item(usize),
}

/// What a reference is set to from its menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    Obj(Option<Entity>),
    /// An asset by its project path.
    Asset(Option<String>),
    /// A key into the project's string tables.
    Key(Option<String>),
    /// A Portal in a `.dimension` file, which a Portal's Leads To leads
    /// into.
    Portal(crate::dimension_views::FilePortal),
}

/// The key a `Bone` field names its bone by, beside its Obj: `{ obj = 3,
/// bone = "hand_r" }`. Its own row, under the field's, picks one of the
/// bones of the model the Obj draws.
pub const BONE: &str = "bone";

/// Whether a path is a `Bone` field's bone, the row under its Obj's.
pub fn is_bone_name(types: &ScriptTypes, behaviour: &str, path: &[Step]) -> bool {
    let Some((Step::Key(key), field)) = path.split_last() else { return false };
    key == BONE && kind_at(types, behaviour, field) == Some(FieldKind::Bone)
}

/// The kind of value at a path, as the scripts' description says.
pub fn kind_at(types: &ScriptTypes, behaviour: &str, path: &[Step]) -> Option<FieldKind> {
    let (Step::Key(first), rest) = path.split_first()? else { return None };
    let mut kind = types.behaviour(behaviour)?.field(first)?.kind.clone();
    for step in rest {
        kind = match (kind, step) {
            (FieldKind::List { element }, Step::Item(_)) => *element,
            (FieldKind::Struct { name }, Step::Key(key)) => {
                types.fields_of(&name).iter().find(|f| same_field(&f.name, key))?.kind.clone()
            }
            _ => return None,
        };
    }
    Some(kind)
}

/// The rows a field shows: its own, then each item of a list or each field
/// of a table, and theirs in turn.
pub fn expand(
    world: &World,
    types: &ScriptTypes,
    entity: Entity,
    behaviour: &str,
    path: Vec<Step>,
    rows: &mut Vec<Vec<Step>>,
) {
    let kind = kind_at(types, behaviour, &path);
    rows.push(path.clone());
    match kind {
        Some(FieldKind::List { .. }) => {
            let items = value_at(world, types, entity, behaviour, &path).and_then(|v| v.as_array().map(Vec::len));
            for item in 0..items.unwrap_or_default() {
                expand(world, types, entity, behaviour, with(&path, Step::Item(item)), rows);
            }
        }
        Some(FieldKind::Struct { name }) => {
            for field in types.fields_of(&name) {
                expand(world, types, entity, behaviour, with(&path, Step::Key(field.name.clone())), rows);
            }
        }
        Some(FieldKind::Bone) => rows.push(with(&path, Step::Key(BONE.to_string()))),
        _ => {}
    }
}

fn with(path: &[Step], step: Step) -> Vec<Step> {
    let mut path = path.to_vec();
    path.push(step);
    path
}

/// What a reference points at: an Obj, or an asset by its project path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Obj(Entity),
    Asset(String),
}

/// What the reference at a path points at, if it is a reference set to
/// something that is there.
pub fn target(world: &World, types: &ScriptTypes, entity: Entity, behaviour: &str, path: &[Step]) -> Option<Target> {
    let value = value_at(world, types, entity, behaviour, path)?;
    match kind_at(types, behaviour, path)? {
        FieldKind::Obj | FieldKind::Behaviour { .. } | FieldKind::Component { .. } | FieldKind::Bone => {
            let target = entity_of(Some(&value))?;
            world.is_alive(target).then_some(Target::Obj(target))
        }
        FieldKind::Asset { .. } | FieldKind::Ref { .. } | FieldKind::Clip => {
            value.as_str().filter(|path| !path.is_empty()).map(|path| Target::Asset(path.to_string()))
        }
        _ => None,
    }
}

/// The fields the scene sets on an Obj's behaviour, as a table, for its
/// inspector; those left as the script starts them are not in it.
pub fn scene_fields(world: &World, entity: Entity, behaviour: &str) -> Option<toml::Value> {
    let spec = specs(world, entity).into_iter().find(|s| s.type_name == behaviour)?;
    Some(toml::Value::Table((*spec.fields).clone()))
}

/// The value at a path as it is now: what the scene set, or what the script
/// starts it as. `None` for nothing, as a reference starts.
pub fn value_at(
    world: &World,
    types: &ScriptTypes,
    entity: Entity,
    behaviour: &str,
    path: &[Step],
) -> Option<toml::Value> {
    let (Step::Key(first), rest) = path.split_first()? else { return None };
    let spec = specs(world, entity).into_iter().find(|s| s.type_name == behaviour)?;
    let declared = types.behaviour(behaviour).and_then(|b| b.field(first));
    let set = spec.fields.iter().find(|(key, _)| same_field(key, first)).map(|(_, v)| v.clone());
    let top = set.or_else(|| declared.and_then(|f| f.default.clone()))?;
    descend(types, top, declared.map(|f| f.kind.clone()), rest)
}

fn descend(types: &ScriptTypes, value: toml::Value, kind: Option<FieldKind>, steps: &[Step]) -> Option<toml::Value> {
    let Some((step, rest)) = steps.split_first() else { return Some(value) };
    match step {
        Step::Item(index) => {
            let element = match kind {
                Some(FieldKind::List { element }) => Some(*element),
                _ => None,
            };
            descend(types, value.as_array()?.get(*index)?.clone(), element, rest)
        }
        Step::Key(key) => {
            let field = struct_field(types, kind.as_ref(), key);
            let set = value.as_table()?.iter().find(|(k, _)| same_field(k, key)).map(|(_, v)| v.clone());
            let found = set.or_else(|| field.and_then(|f| f.default.clone()))?;
            descend(types, found, field.map(|f| f.kind.clone()), rest)
        }
    }
}

fn struct_field<'a>(
    types: &'a ScriptTypes,
    kind: Option<&FieldKind>,
    key: &str,
) -> Option<&'a voxear_engine::script_types::ScriptField> {
    let Some(FieldKind::Struct { name }) = kind else { return None };
    types.fields_of(name).iter().find(|f| same_field(&f.name, key))
}

/// The value at a path as the Inspector shows it.
pub fn get(game: &Game, types: &ScriptTypes, entity: Entity, behaviour: &str, path: &[Step]) -> Value {
    let world = &game.engine.world;
    if let Some(live) = crate::live::get(world, types, entity, behaviour, path) {
        return live;
    }
    let value = value_at(world, types, entity, behaviour, path);
    if is_bone_name(types, behaviour, path) {
        let field = value_at(world, types, entity, behaviour, &path[..path.len() - 1]);
        return bone_choice(world, entity_of(field.as_ref()), value.as_ref().and_then(toml::Value::as_str));
    }
    match kind_at(types, behaviour, path) {
        // A clip as the Animator's shows one: `Walk_Loop · Walks.glb`.
        Some(FieldKind::Clip) => Value::Asset(crate::props::clip_label(
            game,
            value.as_ref().and_then(toml::Value::as_str).unwrap_or_default(),
        )),
        Some(kind) => typed(world, &kind, value.as_ref()),
        None => untyped(world, value.as_ref()),
    }
}

/// A `Bone` field's bone, as a Bone Attachment's shows: one of the bones of
/// the model the Obj it points at draws, none first. A bone the model does
/// not have, or has not loaded yet, stays as it is named until another is
/// picked.
fn bone_choice(world: &World, target: Option<Entity>, bone: Option<&str>) -> Value {
    let mut names = vec!["None".to_string()];
    names.extend(target.map(|target| crate::props::model_bones(world, target)).unwrap_or_default());
    let bone = bone.filter(|bone| !bone.is_empty());
    if let Some(bone) = bone.filter(|bone| !names.iter().skip(1).any(|name| name == bone)) {
        names.push(bone.to_string());
    }
    let index = bone.and_then(|bone| names.iter().skip(1).position(|name| name == bone)).map_or(0, |at| at + 1);
    Value::Choice(index, names)
}

/// The entity a reference holds, `{ entity = n }`, when it holds one.
fn entity_of(value: Option<&toml::Value>) -> Option<Entity> {
    let bits = value?.as_table()?.get("entity")?.as_integer().filter(|&bits| bits != 0)?;
    Some(Entity::from_bits(bits as u64))
}

/// A value shown as its field's kind says.
pub(crate) fn typed(world: &World, kind: &FieldKind, value: Option<&toml::Value>) -> Value {
    match kind {
        FieldKind::Number => Value::Number(value.and_then(number).unwrap_or_default() as f32),
        FieldKind::Whole => {
            Value::Whole(value.and_then(|v| v.as_integer().or_else(|| number(v).map(|f| f as i64))).unwrap_or_default())
        }
        FieldKind::Bool => Value::Toggle(value.and_then(toml::Value::as_bool).unwrap_or_default()),
        FieldKind::Text => Value::Text(value.and_then(toml::Value::as_str).unwrap_or_default().to_string()),
        FieldKind::Localized => Value::Asset(
            value.and_then(toml::Value::as_str).filter(|key| !key.is_empty()).unwrap_or("None").to_string(),
        ),
        FieldKind::Action => {
            let reference = value.and_then(toml::Value::as_str).filter(|id| !id.is_empty());
            let names = world.resource::<voxear_engine::ActionNames>();
            Value::Asset(reference.map_or("None".to_string(), |id| names.map_or(id.to_string(), |n| n.label(id))))
        }
        FieldKind::Enum { names } => {
            let index = match value {
                Some(toml::Value::Integer(i)) => usize::try_from(*i).ok(),
                Some(v) => v.as_str().and_then(|name| names.iter().position(|n| same_field(n, name))),
                None => None,
            };
            Value::Choice(index.unwrap_or_default(), names.clone())
        }
        FieldKind::Vector { size } => {
            Value::Vector(floats(value).filter(|v| v.len() == *size).unwrap_or(vec![0.0; *size]))
        }
        FieldKind::Rotation => Value::Vector(euler(value)),
        FieldKind::Color => {
            let [r, g, b, _] = color(value);
            Value::Color([r, g, b].map(|c| (c * 1000.0).round() / 1000.0))
        }
        FieldKind::Obj | FieldKind::Behaviour { .. } | FieldKind::Component { .. } | FieldKind::Bone => {
            Value::Obj(reference(world, value))
        }
        FieldKind::Asset { .. } | FieldKind::Ref { .. } | FieldKind::Clip => {
            Value::Asset(value.and_then(toml::Value::as_str).filter(|p| !p.is_empty()).unwrap_or("None").to_string())
        }
        FieldKind::List { .. } => Value::List(value.and_then(toml::Value::as_array).map_or(0, Vec::len)),
        FieldKind::Struct { .. } => Value::Group,
        FieldKind::Unsupported { name } => Value::Fixed(value.map_or_else(|| name.clone(), |v| summary(world, v))),
    }
}

/// A value whose script was not found, shown as what the scene wrote.
fn untyped(world: &World, value: Option<&toml::Value>) -> Value {
    match value {
        Some(toml::Value::Float(f)) => Value::Number(*f as f32),
        Some(toml::Value::Integer(i)) => Value::Whole(*i),
        Some(toml::Value::Boolean(b)) => Value::Toggle(*b),
        Some(toml::Value::String(s)) => Value::Text(s.clone()),
        Some(v) if v.as_table().is_some_and(|t| t.contains_key("entity")) => Value::Obj(reference(world, Some(v))),
        Some(v) => match floats(Some(v)).filter(|f| (2..=4).contains(&f.len())) {
            Some(values) => Value::Vector(values),
            None => Value::Fixed(summary(world, v)),
        },
        None => Value::Fixed("None".into()),
    }
}

/// Sets the value at a path. Returns whether it changed.
pub fn set(
    world: &mut World,
    types: &ScriptTypes,
    entity: Entity,
    behaviour: &str,
    path: &[Step],
    value: &Value,
) -> bool {
    if crate::live::is_live(world, types, entity, behaviour, path) {
        return crate::live::set(world, types, entity, behaviour, path, value);
    }
    // A Bone field's bone is picked by name; None names none.
    if let (true, Value::Choice(index, names)) = (is_bone_name(types, behaviour, path), value) {
        let bone = names.get(*index).filter(|_| *index > 0).cloned().unwrap_or_default();
        return set_raw_at(world, types, entity, behaviour, path, toml::Value::String(bone));
    }
    let new = match (value, kind_at(types, behaviour, path)) {
        (Value::Choice(index, names), _) => toml::Value::String(names.get(*index).cloned().unwrap_or_default()),
        (Value::Number(n), _) => toml::Value::Float(f64::from(*n)),
        (Value::Whole(n), _) => toml::Value::Integer(*n),
        (Value::Toggle(b), _) => toml::Value::Boolean(*b),
        (Value::Text(text), _) => toml::Value::String(text.clone()),
        (Value::Vector(values), _) => {
            toml::Value::Array(values.iter().map(|&v| toml::Value::Float(f64::from(v))).collect())
        }
        // The Inspector picks red, green and blue; alpha stays as it was.
        (Value::Color([r, g, b]), Some(FieldKind::Color)) => {
            let [.., a] = color(value_at(world, types, entity, behaviour, path).as_ref());
            let tidy = |c: f32| toml::Value::Float((f64::from(c) * 10_000.0).round() / 10_000.0);
            toml::Value::Array([*r, *g, *b, a].map(tidy).to_vec())
        }
        _ => return false,
    };
    if value_at(world, types, entity, behaviour, path).as_ref() == Some(&new) {
        return false;
    }
    change(world, types, entity, behaviour, path, |slot| *slot = new)
}

/// Sets the value at a path to one as a scene writes it. Returns whether it
/// changed.
pub fn set_raw_at(
    world: &mut World,
    types: &ScriptTypes,
    entity: Entity,
    behaviour: &str,
    path: &[Step],
    value: toml::Value,
) -> bool {
    if value_at(world, types, entity, behaviour, path).as_ref() == Some(&value) {
        return false;
    }
    change(world, types, entity, behaviour, path, |slot| *slot = value)
}

/// Sets a top-level field for the scene to a value as a scene writes it,
/// under the name the scene already uses for it, if any.
pub fn set_raw(world: &mut World, entity: Entity, behaviour: &str, name: &str, value: toml::Value) -> bool {
    let Some(spec) = spec_mut(world, entity, behaviour) else { return false };
    let fields = Arc::make_mut(&mut spec.fields);
    let key = fields.keys().find(|key| same_field(key, name)).cloned().unwrap_or_else(|| name.to_string());
    fields.insert(key, value);
    true
}

/// Points a reference at what its menu picked. A top-level asset set to
/// nothing goes back to what the script starts it as, which is nothing.
pub fn pick(
    world: &mut World,
    types: &ScriptTypes,
    entity: Entity,
    behaviour: &str,
    path: &[Step],
    pick: &Pick,
) -> bool {
    let new = match pick {
        // A Bone field keeps its bone when the Obj picked has one of the same name.
        Pick::Obj(Some(target)) if kind_at(types, behaviour, path) == Some(FieldKind::Bone) => {
            let bone = with(path, Step::Key(BONE.to_string()));
            let named = value_at(world, types, entity, behaviour, &bone).and_then(|v| v.as_str().map(str::to_string));
            let kept = named.filter(|name| crate::props::model_bones(world, *target).contains(name));
            let bits = toml::Value::Integer(target.to_bits() as i64);
            let mut table = toml::Table::from_iter([("entity".to_string(), bits)]);
            table.extend(kept.map(|name| (BONE.to_string(), toml::Value::String(name))));
            toml::Value::Table(table)
        }
        Pick::Obj(Some(target)) => toml::Value::Table(toml::Table::from_iter([(
            "entity".to_string(),
            toml::Value::Integer(target.to_bits() as i64),
        )])),
        Pick::Obj(None) => toml::Value::Table(toml::Table::new()),
        Pick::Asset(Some(asset)) | Pick::Key(Some(asset)) => toml::Value::String(asset.clone()),
        Pick::Asset(None) | Pick::Key(None) if path.len() == 1 => return reset(world, entity, behaviour, path),
        Pick::Asset(None) | Pick::Key(None) => toml::Value::String(String::new()),
        // Only a Portal's Leads To takes a Portal of a dimension's file.
        Pick::Portal(_) => return false,
    };
    change(world, types, entity, behaviour, path, |slot| *slot = new)
}

/// Adds an item to the end of a list, as a new one of its kind starts.
pub fn add_item(world: &mut World, types: &ScriptTypes, entity: Entity, behaviour: &str, list: &[Step]) -> bool {
    let Some(FieldKind::List { element }) = kind_at(types, behaviour, list) else { return false };
    let item = blank(types, &element);
    change(world, types, entity, behaviour, list, |slot| match slot.as_array_mut() {
        Some(items) => items.push(item),
        None => *slot = toml::Value::Array(vec![item]),
    })
}

/// Moves a list's item from one place to another.
pub fn move_item(
    world: &mut World,
    types: &ScriptTypes,
    entity: Entity,
    behaviour: &str,
    list: &[Step],
    from: usize,
    to: usize,
) -> bool {
    change(world, types, entity, behaviour, list, |slot| {
        if let Some(items) = slot.as_array_mut().filter(|items| from < items.len() && to < items.len()) {
            let item = items.remove(from);
            items.insert(to, item);
        }
    })
}

/// Takes an item out of its list.
pub fn remove_item(world: &mut World, types: &ScriptTypes, entity: Entity, behaviour: &str, item: &[Step]) -> bool {
    let Some((Step::Item(index), list)) = item.split_last() else { return false };
    let index = *index;
    change(world, types, entity, behaviour, list, |slot| {
        if let Some(items) = slot.as_array_mut().filter(|items| index < items.len()) {
            items.remove(index);
        }
    })
}

/// Takes a field back to what the script starts it as: the scene no longer
/// sets it. Only whole fields can be, not values inside them.
pub fn reset(world: &mut World, entity: Entity, behaviour: &str, path: &[Step]) -> bool {
    let [Step::Key(name)] = path else { return false };
    let Some(spec) = spec_mut(world, entity, behaviour) else { return false };
    let Some(key) = spec.fields.keys().find(|key| same_field(key, name)).cloned() else { return false };
    Arc::make_mut(&mut spec.fields).remove(&key);
    true
}

/// Changes the value at a path in place, first setting the whole field for
/// the scene as it is now, if the scene does not set it yet.
fn change(
    world: &mut World,
    types: &ScriptTypes,
    entity: Entity,
    behaviour: &str,
    path: &[Step],
    change: impl FnOnce(&mut toml::Value),
) -> bool {
    let Some((Step::Key(first), rest)) = path.split_first() else { return false };
    let now = value_at(world, types, entity, behaviour, &path[..1]);
    let kind = kind_at(types, behaviour, &path[..1]);
    let Some(spec) = spec_mut(world, entity, behaviour) else { return false };
    let fields = Arc::make_mut(&mut spec.fields);
    let key = fields.keys().find(|key| same_field(key, first)).cloned().unwrap_or_else(|| first.clone());
    let blank_top = || kind.as_ref().map_or_else(|| toml::Value::Table(toml::Table::new()), |k| blank(types, k));
    let top = fields.entry(key).or_insert_with(|| now.unwrap_or_else(blank_top));
    let Some(slot) = descend_mut(types, top, kind, rest) else { return false };
    change(slot);
    true
}

/// The values of a behaviour of an Obj, to change: the running one's while
/// the game plays, which the editor gives the running instance, or else the
/// scene's.
fn spec_mut<'w>(world: &'w mut World, entity: Entity, behaviour: &str) -> Option<&'w mut BehaviourSpec> {
    if world.has::<Behaviours>(entity) {
        let running = world.get_mut::<Behaviours>(entity)?;
        return running.0.iter_mut().find(|b| b.spec.type_name == behaviour).map(|b| &mut b.spec);
    }
    world.get_mut::<EditBehaviours>(entity)?.0.iter_mut().find(|s| s.type_name == behaviour)
}

/// [`descend`], for changing: a table's field the scene left out is set to
/// what the script starts it as on the way.
fn descend_mut<'a>(
    types: &ScriptTypes,
    value: &'a mut toml::Value,
    kind: Option<FieldKind>,
    steps: &[Step],
) -> Option<&'a mut toml::Value> {
    let Some((step, rest)) = steps.split_first() else { return Some(value) };
    match step {
        Step::Item(index) => {
            let element = match kind {
                Some(FieldKind::List { element }) => Some(*element),
                _ => None,
            };
            descend_mut(types, value.as_array_mut()?.get_mut(*index)?, element, rest)
        }
        Step::Key(key) => {
            let field = struct_field(types, kind.as_ref(), key).cloned();
            let table = value.as_table_mut()?;
            let name = table.keys().find(|k| same_field(k, key)).cloned().unwrap_or_else(|| key.clone());
            let starts = || {
                field.as_ref().map_or_else(
                    || toml::Value::Table(toml::Table::new()),
                    |f| f.default.clone().unwrap_or_else(|| blank(types, &f.kind)),
                )
            };
            let slot = table.entry(name).or_insert_with(starts);
            descend_mut(types, slot, field.map(|f| f.kind), rest)
        }
    }
}

/// A new value of a kind, as an item added to a list starts.
fn blank(types: &ScriptTypes, kind: &FieldKind) -> toml::Value {
    match kind {
        FieldKind::Number => toml::Value::Float(0.0),
        FieldKind::Whole => toml::Value::Integer(0),
        FieldKind::Bool => toml::Value::Boolean(false),
        FieldKind::Text
        | FieldKind::Localized
        | FieldKind::Action
        | FieldKind::Asset { .. }
        | FieldKind::Ref { .. }
        | FieldKind::Clip => {
            toml::Value::String(String::new())
        }
        FieldKind::Enum { names } => toml::Value::String(names.first().cloned().unwrap_or_default()),
        FieldKind::Vector { size } => toml::Value::Array(vec![toml::Value::Float(0.0); *size]),
        FieldKind::Rotation => toml::Value::Array(vec![toml::Value::Float(0.0); 3]),
        FieldKind::Color => toml::Value::Array(vec![toml::Value::Float(1.0); 4]),
        FieldKind::List { .. } => toml::Value::Array(Vec::new()),
        FieldKind::Struct { name } => toml::Value::Table(
            types
                .fields_of(name)
                .iter()
                .map(|f| (f.name.clone(), f.default.clone().unwrap_or_else(|| blank(types, &f.kind))))
                .collect(),
        ),
        FieldKind::Obj
        | FieldKind::Bone
        | FieldKind::Behaviour { .. }
        | FieldKind::Component { .. }
        | FieldKind::Unsupported { .. } => toml::Value::Table(toml::Table::new()),
    }
}

/// What an Obj, behaviour or component reference can point at: Objs in the
/// same scene as the Obj it is on, as a scene can only save those, and for
/// a behaviour or component, those that have one of its type. Nothing comes
/// first.
pub fn obj_choices(game: &Game, types: &ScriptTypes, entity: Entity, kind: &FieldKind) -> Vec<(String, Pick)> {
    let world = &game.engine.world;
    // An Obj the editor made for itself, as a data asset shows on, is in no scene to point into.
    if world.has::<EditorOnly>(entity) {
        return vec![("None".into(), Pick::Obj(None))];
    }
    let scene = game.levels.scene_of(entity);
    let fits = |target: Entity| match kind {
        FieldKind::Behaviour { name } => specs(world, target)
            .iter()
            .any(|s| s.type_name == *name || types.behaviour(&s.type_name).is_some_and(|b| b.is_a(name))),
        FieldKind::Component { name } => has_component(world, target, name),
        _ => true,
    };
    let mut found: Vec<(String, Pick)> = world
        .query_ref::<(Entity, &Name)>()
        .without::<EditorOnly>()
        .without::<Destroying>()
        .into_iter()
        .filter(|(target, _)| game.levels.scene_of(*target) == scene && fits(*target))
        .map(|(target, name)| (name.0.clone(), Pick::Obj(Some(target))))
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found.insert(0, ("None".into(), Pick::Obj(None)));
    found
}

/// The project's assets an asset field can take, by path, with nothing
/// first: for a Definition, its own data assets; otherwise those of the
/// built-in kind its type's name says.
pub fn asset_choices(game: &Game, types: &ScriptTypes, kind: &FieldKind) -> Vec<(String, Pick)> {
    let (FieldKind::Asset { asset } | FieldKind::Ref { asset }) = kind else { return Vec::new() };
    // Before the names below, which a Definition's own may share.
    if types.definition(asset).is_some() {
        return data_assets(game, types, asset);
    }
    let wanted = match asset.rsplit('.').next() {
        Some("MotionSetState") => return set_parts(game, STATE_PART),
        Some("MotionAction") => return set_parts(game, ACTION_PART),
        Some("MotionMark") => return set_parts(game, MARK_PART),
        Some("GunHandling") => Some(AssetKind::GunHandling),
        Some("ParticleGraph") => {
            // None, then the project's particle graphs by their paths, as a Particle System's Graph lists them.
            let mut paths: Vec<String> =
                game.content.shaders().particle_graphs.iter().map(|graph| graph.path.clone()).collect();
            paths.sort();
            let mut found = vec![("None".to_string(), Pick::Asset(None))];
            found.extend(paths.into_iter().map(|path| (path.clone(), Pick::Asset(Some(path)))));
            return found;
        }
        Some("ParticleEffect") => {
            // None, the starters, then the project's own, as a Particle System's Effect lists them.
            let mut found = vec![("None".to_string(), Pick::Asset(None))];
            let starters = voxear_render::Starter::ALL;
            found.extend(starters.map(|starter| (starter.name().to_string(), Pick::Asset(Some(starter.reference())))));
            found.extend(assets_of(game, Some(AssetKind::Particles)).into_iter().skip(1));
            return found;
        }
        Some("GunHandlingAction") => return handling_actions(game),
        _ => built_in_kind(asset),
    };
    assets_of(game, wanted)
}

/// The kind of file the C# asset type `asset` names, by its name, for the
/// types that are one kind of file each.
fn built_in_kind(asset: &str) -> Option<AssetKind> {
    match asset.rsplit('.').next() {
        Some("Prefab") => Some(AssetKind::Prefab),
        Some("Material" | "MaterialAsset") => Some(AssetKind::Material),
        Some("UiDocumentAsset") => Some(AssetKind::Ui),
        Some("Texture") => Some(AssetKind::Texture),
        Some("Model" | "ModelAsset") => Some(AssetKind::Model),
        Some("Scene" | "SceneAsset") => Some(AssetKind::Scene),
        Some("Level" | "LevelAsset") => Some(AssetKind::Level),
        Some("Dimension") => Some(AssetKind::Dimension),
        Some("Sound") => Some(AssetKind::Sound),
        Some("LightProfile") => Some(AssetKind::LightProfile),
        Some("LightingSettings") => Some(AssetKind::Lighting),
        Some("LookPack") => Some(AssetKind::LookPack),
        Some("TexturePack") => Some(AssetKind::TexturePack),
        Some("ShaderPack") => Some(AssetKind::ShaderPack),
        Some("MotionSet") => Some(AssetKind::MotionSet),
        Some("AnimationGraph") => Some(AssetKind::AnimationGraph),
        Some("Block") => Some(AssetKind::Block),
        Some("Biome") => Some(AssetKind::Biome),
        Some("Structure") => Some(AssetKind::Structure),
        Some("Plant") => Some(AssetKind::Plant),
        Some("VoxelPrint") => Some(AssetKind::VoxelPrint),
        Some("SpriteSheetAsset") => Some(AssetKind::SpriteSheet),
        Some("TileAsset") => Some(AssetKind::Tile),
        _ => None,
    }
}

/// Whether the project's file at `path` is an asset of the C# type `asset`
/// names, as a `Ref<T>` of it takes: a file of the built-in kind its name
/// says, or a data asset holding that Definition.
pub(crate) fn is_asset_of(game: &Game, types: &ScriptTypes, asset: &str, path: &str) -> bool {
    let db = game.content.db();
    let Some(entry) = db.guid_of(path).and_then(|guid| db.get(guid)) else { return false };
    if types.definition(asset).is_some() {
        return entry.kind == AssetKind::Data && holds(game, types, entry.guid, asset);
    }
    let kind = match asset.rsplit('.').next() {
        Some("ParticleEffect") => Some(AssetKind::Particles),
        Some("GunHandling") => Some(AssetKind::GunHandling),
        _ => built_in_kind(asset),
    };
    kind == Some(entry.kind)
}

/// The project's data assets that hold `definition`, or a Definition
/// deriving from it, by path, with nothing first.
pub(crate) fn data_assets(game: &Game, types: &ScriptTypes, definition: &str) -> Vec<(String, Pick)> {
    let db = game.content.db();
    let mut paths: Vec<String> = db
        .entries()
        .filter(|e| e.kind == AssetKind::Data && holds(game, types, e.guid, definition))
        .map(|e| e.path.clone())
        .collect();
    paths.sort();
    let mut found = vec![("None".to_string(), Pick::Asset(None))];
    found.extend(paths.into_iter().map(|path| (path.clone(), Pick::Asset(Some(path)))));
    found
}

/// Whether the data asset `guid` holds `definition`, or one deriving from
/// it, as its `type` names.
pub(crate) fn holds(game: &Game, types: &ScriptTypes, guid: voxear_assets::AssetGuid, definition: &str) -> bool {
    let held = game.content.peek_data_type(guid);
    held.is_some_and(|held| held == definition || types.definition(&held).is_some_and(|d| d.is_a(definition)))
}

/// The states, actions or marks of the project's Motion Sets, as
/// `Sets/Hero.motionset#action:Cast`, each named with its set, with
/// nothing first.
fn set_parts(game: &Game, part: &str) -> Vec<(String, Pick)> {
    let db = game.content.db();
    let sets = db.entries().filter(|e| e.kind == AssetKind::MotionSet);
    let mut sets: Vec<_> = sets.map(|e| (e.path.clone(), e.guid)).collect();
    sets.sort();
    let mut found = vec![("None".to_string(), Pick::Asset(None))];
    for (path, guid) in sets {
        let Some(set) = game.content.peek_motion_set(guid) else { continue };
        let names: Vec<String> = match part {
            STATE_PART => set.states.iter().map(|state| state.name.clone()).collect(),
            ACTION_PART => set.actions.iter().map(|action| action.name.clone()).collect(),
            _ => set.actions.iter().flat_map(|action| action.marks.iter().map(|mark| mark.name.clone())).collect(),
        };
        let file = path.rsplit('/').next().unwrap_or(&path).trim_end_matches(".motionset").to_string();
        let mut seen = std::collections::HashSet::new();
        for name in names.into_iter().filter(|name| !name.is_empty() && seen.insert(name.clone())) {
            found.push((format!("{name} · {file}"), Pick::Asset(Some(format!("{path}#{part}{name}")))));
        }
    }
    found
}

/// The actions of the project's Gun Handlings' own, as
/// `Guns/Rifle.gunhandling#action:Inspect`, each named with its handling,
/// with nothing first.
fn handling_actions(game: &Game) -> Vec<(String, Pick)> {
    let db = game.content.db();
    let mut handlings: Vec<_> =
        db.entries().filter(|e| e.kind == AssetKind::GunHandling).map(|e| (e.path.clone(), e.guid)).collect();
    handlings.sort();
    let mut found = vec![("None".to_string(), Pick::Asset(None))];
    for (path, guid) in handlings {
        let Some(handling) = game.content.peek_gun_handling(guid) else { continue };
        let file = path.rsplit('/').next().unwrap_or(&path).trim_end_matches(".gunhandling").to_string();
        for action in handling.actions.iter().filter(|action| !action.name.is_empty()) {
            let name = &action.name;
            found.push((format!("{name} · {file}"), Pick::Asset(Some(format!("{path}#{ACTION_PART}{name}")))));
        }
    }
    found
}

/// The project's assets of a kind, or of every kind, by path, with nothing
/// first.
pub fn assets_of(game: &Game, wanted: Option<AssetKind>) -> Vec<(String, Pick)> {
    let mut paths: Vec<String> = game
        .content
        .db()
        .entries()
        .filter(|e| wanted.is_none_or(|kind| e.kind == kind))
        .map(|e| e.path.clone())
        .collect();
    paths.sort();
    let mut found = vec![("None".to_string(), Pick::Asset(None))];
    found.extend(paths.into_iter().map(|path| (path.clone(), Pick::Asset(Some(path)))));
    found
}

/// The keys of the project's string tables a `LocalizedString` field can
/// take, in order, with nothing first.
pub fn key_choices(game: &Game) -> Vec<(String, Pick)> {
    let localization = game.engine.world.resource::<voxear_engine::localization::Localization>();
    let mut keys: Vec<String> = localization.map(|l| l.keys().map(str::to_string).collect()).unwrap_or_default();
    keys.sort();
    let mut found = vec![("None".to_string(), Pick::Key(None))];
    found.extend(keys.into_iter().map(|key| (key.clone(), Pick::Key(Some(key)))));
    found
}

/// The project's input actions an `InputActionRef` field can name, as
/// `Map/Name`, each by its id, none first.
pub fn action_choices(game: &Game) -> Vec<(String, Pick)> {
    let file = game.input.authored_file();
    let mut found = vec![("None".to_string(), Pick::Key(None))];
    for map in &file.maps {
        for action in map.actions.iter().filter(|action| !action.id.is_empty()) {
            found.push((format!("{}/{}", map.name, action.name), Pick::Key(Some(action.id.clone()))));
        }
    }
    found
}

/// Why a reference cannot take what was dropped on it, for the status bar.
pub fn why_not(game: &Game, types: &ScriptTypes, entity: Entity, kind: &FieldKind, pick: &Pick) -> String {
    let world = &game.engine.world;
    // A data asset of another Definition says which it holds.
    if let (Pick::Asset(Some(path)), FieldKind::Asset { asset } | FieldKind::Ref { asset }) = (pick, kind)
        && types.definition(asset).is_some()
        && let Some(held) = game.content.db().guid_of(path).and_then(|guid| game.content.peek_data_type(guid))
    {
        let file = path.rsplit('/').next().unwrap_or(path);
        return format!("{file} holds {}, not {}", short(&held), short(asset));
    }
    match (pick, kind) {
        (Pick::Obj(Some(target)), FieldKind::Asset { asset } | FieldKind::Ref { asset }) => {
            format!("{} is an Obj; the field takes a {}", name_of(world, *target), short(asset))
        }
        (Pick::Obj(Some(target)), FieldKind::Clip) => {
            format!("{} is an Obj; the field takes a clip", name_of(world, *target))
        }
        (Pick::Obj(Some(_)), _) if world.has::<EditorOnly>(entity) => "A data asset cannot point at an Obj".into(),
        (Pick::Obj(Some(target)), _) if game.levels.scene_of(*target) != game.levels.scene_of(entity) => {
            format!("{} is in another scene, which this scene cannot point into", name_of(world, *target))
        }
        (Pick::Obj(Some(target)), FieldKind::Behaviour { name }) => {
            format!("{} has no {}", name_of(world, *target), short(name))
        }
        (Pick::Obj(Some(target)), FieldKind::Component { name }) => {
            format!("{} has no {}", name_of(world, *target), nice_name(short(name)))
        }
        (Pick::Asset(Some(path)), FieldKind::Asset { asset } | FieldKind::Ref { asset }) => {
            format!("{} is not a {}", path.rsplit('/').next().unwrap_or(path), short(asset))
        }
        (Pick::Asset(Some(path)), _) => {
            format!("{} is an asset; the field takes an Obj", path.rsplit('/').next().unwrap_or(path))
        }
        _ => "That does not fit the field".into(),
    }
}

/// What a reference field takes, by the short name of its type: "Prefab",
/// "Spinner", or "Obj".
pub fn takes(kind: &FieldKind) -> &str {
    match kind {
        FieldKind::Asset { asset } | FieldKind::Ref { asset } => short(asset),
        FieldKind::Behaviour { name } | FieldKind::Component { name } => short(name),
        FieldKind::Localized => "Text",
        FieldKind::Action => "Input Action",
        FieldKind::Clip => "Clip",
        _ => "Obj",
    }
}

/// Whether an Obj has the engine component a component field names by its
/// C# type, as `Voxear.AudioSource`.
fn has_component(world: &World, entity: Entity, name: &str) -> bool {
    component_check(name).is_some_and(|has| has(world, entity))
}

/// How to tell an Obj has the engine component a script's field names by
/// its C# type, as `Light`; `None` for a type that is not one. Every C#
/// component of Voxear.Core is here, as a test checks.
fn component_check(name: &str) -> Option<fn(&World, Entity) -> bool> {
    use voxear_engine::{animation, heat, map};
    Some(match short(name) {
        "AudioSource" => |world, entity| world.has::<AudioSource>(entity),
        "BlockMob" => |world, entity| world.has::<voxear_engine::block_mob::BlockMob>(entity),
        "NavAgent" => |world, entity| world.has::<voxear_engine::nav_agent::NavAgent>(entity),
        "NavArea" => |world, entity| world.has::<voxear_engine::navigation::NavArea>(entity),
        "NavLink" => |world, entity| world.has::<voxear_engine::navigation::NavLink>(entity),
        "GroundFit" => |world, entity| world.has::<voxear_engine::ground_fit::GroundFit>(entity),
        "Road" => |world, entity| world.has::<voxear_engine::roads::Road>(entity),
        "AreaFill" => |world, entity| world.has::<voxear_engine::roads::AreaFill>(entity),
        "WorldArea" => |world, entity| world.has::<voxear_engine::world_areas::WorldArea>(entity),
        "AreaDefaults" => |world, entity| world.has::<voxear_engine::world_areas::AreaDefaults>(entity),
        "Route" => |world, entity| world.has::<voxear_engine::world_routes::Route>(entity),
        "RouteStop" => |world, entity| world.has::<voxear_engine::world_routes::RouteStop>(entity),
        "Placement" => |world, entity| world.has::<voxear_engine::prefab_placing::Placement>(entity),
        "PrefabBrush" => |world, entity| world.has::<voxear_engine::prefab_placing::PrefabBrush>(entity),
        "Walkable" => |world, entity| world.has::<voxear_engine::walkable_models::Walkable>(entity),
        "StreamsWithGround" => |world, entity| world.has::<voxear_engine::ground_streaming::StreamsWithGround>(entity),
        "NavObstacle" => |world, entity| world.has::<voxear_engine::nav_obstacle::NavObstacle>(entity),
        "CameraRig" => |world, entity| world.has::<voxear_engine::camera_rigs::CameraRig>(entity),
        "CrowdMember" => |world, entity| world.has::<voxear_engine::crowds::CrowdMember>(entity),
        "Animator" => |world, entity| world.has::<animation::Animator>(entity),
        "BoneAttachment" => |world, entity| world.has::<animation::BoneAttachment>(entity),
        "Buoyancy" => |world, entity| world.has::<voxear_engine::water::Buoyancy>(entity),
        "Camera" => |world, entity| world.has::<voxear_render::Camera>(entity),
        "CharacterController" => |world, entity| world.has::<CharacterController>(entity),
        "Collider" => |world, entity| world.has::<Collider>(entity),
        "Collider2D" => |world, entity| world.has::<Collider2D>(entity),
        "FirstPersonView" => |world, entity| world.has::<voxear_engine::first_person::FirstPersonView>(entity),
        "ForceField" => |world, entity| world.has::<voxear_render::ForceField>(entity),
        "HeatBody" => |world, entity| world.has::<heat::HeatBody>(entity),
        "HeatSource" => |world, entity| world.has::<heat::HeatSource>(entity),
        "HeatZone" => |world, entity| world.has::<heat::HeatZone>(entity),
        "Joint" => |world, entity| world.has::<Joint>(entity),
        "Light" => |world, entity| world.has::<voxear_render::Light>(entity),
        "Map" => |world, entity| world.has::<map::Map>(entity),
        "MapMarker" => |world, entity| world.has::<map::MapMarker>(entity),
        "Mist" => |world, entity| world.has::<voxear_render::Mist>(entity),
        "Distortion" => |world, entity| world.has::<voxear_render::Distortion>(entity),
        "Decal" => |world, entity| world.has::<voxear_render::Decal>(entity),
        "SpriteRenderer" => |world, entity| world.has::<voxear_render::SpriteRenderer>(entity),
        "SpriteAnimator" => |world, entity| world.has::<voxear_render::SpriteAnimator>(entity),
        "Grid" => |world, entity| world.has::<voxear_engine::two_d::tilemaps::Grid>(entity),
        "Tilemap" => |world, entity| world.has::<voxear_engine::two_d::tilemaps::Tilemap>(entity),
        "TilemapCollider2D" => |world, entity| world.has::<voxear_engine::two_d::tilemaps::TilemapCollider2D>(entity),
        "Light2D" => |world, entity| world.has::<voxear_render::Light2D>(entity),
        "ShadowCaster2D" => |world, entity| world.has::<voxear_render::ShadowCaster2D>(entity),
        "PixelPerfectCamera" => |world, entity| world.has::<voxear_engine::two_d::pixel_camera::PixelPerfectCamera>(entity),
        "MobMotion" => |world, entity| world.has::<animation::MobMotion>(entity),
        "ModelRenderer" => |world, entity| world.has::<voxear_render::ModelRenderer>(entity),
        "MotionMatcher" => |world, entity| world.has::<animation::MotionMatcher>(entity),
        "ParticleSystem" => |world, entity| world.has::<voxear_render::ParticleSystem>(entity),
        "Portal" => |world, entity| world.has::<voxear_render::Portal>(entity),
        "ReflectionProbe" => |world, entity| world.has::<voxear_render::ReflectionProbe>(entity),
        "ReverbProbe" => |world, entity| world.has::<voxear_engine::reverb_probes::ReverbProbe>(entity),
        "Lightmap" => |world, entity| world.has::<voxear_render::Lightmap>(entity),
        "LightProbeGroup" => |world, entity| world.has::<voxear_render::LightProbeGroup>(entity),
        "Rigidbody" => |world, entity| world.has::<Rigidbody>(entity),
        "Rigidbody2D" => |world, entity| world.has::<Rigidbody2D>(entity),
        "ScreenUi" => |world, entity| world.has::<voxear_engine::screen_ui::ScreenUi>(entity),
        "LocalizedText" => |world, entity| world.has::<voxear_engine::localized_text::LocalizedText>(entity),
        "Smoke" => |world, entity| world.has::<voxear_render::Smoke>(entity),
        "VoxelVolume" => |world, entity| world.has::<voxear_render::VoxelVolume>(entity),
        "UiPanel" => |world, entity| world.has::<voxear_render::UiPanel>(entity),
        "Vehicle" => |world, entity| world.has::<Vehicle>(entity),
        "Wheel" => |world, entity| world.has::<Wheel>(entity),
        "WaterWake" => |world, entity| world.has::<voxear_render::WaterWake>(entity),
        "DryArea" => |world, entity| world.has::<voxear_render::DryArea>(entity),
        "VoxelVolume" => |world, entity| world.has::<voxear_render::VoxelVolume>(entity),
        "PostVolume" => |world, entity| world.has::<voxear_render::PostVolume>(entity),
        "WindZone" => |world, entity| world.has::<voxear_render::WindZone>(entity),
        "Ocean" => |world, entity| world.has::<voxear_render::Ocean>(entity),
        "Pool" => |world, entity| world.has::<voxear_render::Pool>(entity),
        "WaterStream" => |world, entity| world.has::<voxear_render::Stream>(entity),
        "LodGroup" => |world, entity| world.has::<voxear_render::LodGroup>(entity),
        "FoliageRenderer" => |world, entity| world.has::<voxear_render::Foliage>(entity),
        _ => return None,
    })
}

fn name_of(world: &World, entity: Entity) -> String {
    world.get::<Name>(entity).map_or_else(|| "That Obj".into(), |n| n.0.clone())
}

fn short(name: &str) -> &str {
    name.rsplit(['.', '+']).next().unwrap_or(name)
}

fn number(value: &toml::Value) -> Option<f64> {
    value.as_float().or_else(|| value.as_integer().map(|i| i as f64))
}

fn floats(value: Option<&toml::Value>) -> Option<Vec<f32>> {
    let items = value?.as_array()?;
    let numbers: Vec<f32> = items.iter().filter_map(number).map(|f| f as f32).collect();
    (numbers.len() == items.len()).then_some(numbers)
}

/// A colour's red, green, blue and alpha, as scenes write one: `"#ff8800"`
/// or `"#ff880080"`, or three or four numbers. White when there is none.
fn color(value: Option<&toml::Value>) -> [f32; 4] {
    if let Some(hex) = value.and_then(toml::Value::as_str) {
        let digits = hex.trim_start_matches('#');
        let Ok(bits) = u32::from_str_radix(digits, 16) else { return [1.0; 4] };
        let bits = match digits.len() {
            6 => bits << 8 | 0xff,
            8 => bits,
            _ => return [1.0; 4],
        };
        return bits.to_be_bytes().map(|b| f32::from(b) / 255.0);
    }
    match floats(value).as_deref() {
        Some(&[r, g, b]) => [r, g, b, 1.0],
        Some(&[r, g, b, a]) => [r, g, b, a],
        _ => [1.0; 4],
    }
}

/// A rotation as Euler degrees, as scenes write one; four numbers are a
/// quaternion, turned into degrees in the same order.
fn euler(value: Option<&toml::Value>) -> Vec<f32> {
    match floats(value).as_deref() {
        Some([x, y, z]) => vec![*x, *y, *z],
        Some([x, y, z, w]) => {
            let (y, x, z) = Quat::from_xyzw(*x, *y, *z, *w).normalize().to_euler(EulerRot::YXZ);
            [x, y, z].iter().map(|a| a.to_degrees()).collect()
        }
        _ => vec![0.0; 3],
    }
}

/// A reference by the name of the Obj it points at.
fn reference(world: &World, value: Option<&toml::Value>) -> String {
    match value.and_then(|v| v.as_table()).and_then(|t| t.get("entity")).and_then(toml::Value::as_integer) {
        None | Some(0) => "None".into(),
        Some(bits) => world.get::<Name>(Entity::from_bits(bits as u64)).map_or("Missing".into(), |n| n.0.clone()),
    }
}

/// A value shown rather than edited, as the scene would write it.
fn summary(world: &World, value: &toml::Value) -> String {
    match value {
        toml::Value::Table(table) if table.contains_key("entity") || table.is_empty() => reference(world, Some(value)),
        toml::Value::Array(items) => format!("{} items", items.len()),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every engine component a script's field can name, as Voxear.Core's C# declares them
    /// (`struct Light : IObjComponent`), is one the editor can tell an Obj has, so the field offers those Objs.
    #[test]
    fn every_engine_component_a_field_can_name_is_known() {
        fn declared(folder: &std::path::Path, found: &mut Vec<String>) {
            for entry in std::fs::read_dir(folder).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    declared(&path, found);
                } else if path.extension().is_some_and(|e| e == "cs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    let components = text.lines().filter(|line| {
                        let declared =
                            line.contains(" struct ") || (line.contains(" class ") && !line.contains("abstract"));
                        declared && (line.contains("IObjComponent") || line.contains(": WholeComponent"))
                    });
                    for line in components {
                        let kind = if line.contains(" struct ") { " struct " } else { " class " };
                        let after = line.split(kind).nth(1).unwrap_or_default();
                        let name: String = after.chars().take_while(|c| c.is_alphanumeric()).collect();
                        found.push(name);
                    }
                }
            }
        }
        let mut names = Vec::new();
        declared(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../managed/Voxear.Core"), &mut names);
        assert!(names.len() >= 20, "found only {names:?}");
        let unknown: Vec<&String> = names.iter().filter(|name| component_check(name).is_none()).collect();
        assert!(unknown.is_empty(), "a field naming these offers no Objs: {unknown:?}");
    }

    /// An arm drawing a model with a hand, and a holder whose Bone field
    /// points at it: the field shows its Obj, with a row under it for the
    /// bone, which offers the model's bones and keeps the one picked; a bone
    /// stays with an Obj picked whose model has one of its name.
    #[test]
    fn a_bone_field_shows_its_obj_then_a_bone_of_its_model() {
        use voxear_render::{Bone, BonePose, ModelAnimation, ModelRenderer, Skeleton};
        let bone = |name: &str, parent| Bone { name: name.into(), parent, rest: BonePose::default() };
        let skeleton = Skeleton { bones: vec![bone("Root", None), bone("hand_r", Some(0))] };
        let animation = Arc::new(ModelAnimation { skeleton, skins: Vec::new(), clips: Vec::new() });
        let model = || ModelRenderer { animation: Some(animation.clone()), ..ModelRenderer::new(Vec::new()) };
        let mut world = World::new();
        let arm = world.spawn((Name("Arm".into()), voxear_scene::Transform::IDENTITY, model()));
        let other = world.spawn((Name("Other".into()), voxear_scene::Transform::IDENTITY, model()));
        let holder = world.spawn((Name("Holder".into()), EditBehaviours(vec![BehaviourSpec::new("Hello.Holder")])));
        let text = r#"{"behaviours": [{"name": "Hello.Holder", "fields": [
            { "name": "grip", "type": { "kind": "bone" }, "default": null }
        ]}], "types": {}}"#;
        let types = voxear_engine::script_types::parse(text).unwrap();
        let grip = vec![Step::Key("grip".into())];
        let bone_row = vec![Step::Key("grip".into()), Step::Key(BONE.into())];

        let mut rows = Vec::new();
        expand(&world, &types, holder, "Hello.Holder", grip.clone(), &mut rows);
        assert_eq!(rows, [grip.clone(), bone_row.clone()], "the Obj, then its bone");
        assert!(is_bone_name(&types, "Hello.Holder", &bone_row) && !is_bone_name(&types, "Hello.Holder", &grip));
        assert!(pick(&mut world, &types, holder, "Hello.Holder", &grip, &Pick::Obj(Some(arm))));
        let shown = bone_choice(&world, Some(arm), None);
        assert_eq!(shown, Value::Choice(0, vec!["None".into(), "Root".into(), "hand_r".into()]));

        let picked = Value::Choice(2, vec!["None".into(), "Root".into(), "hand_r".into()]);
        assert!(set(&mut world, &types, holder, "Hello.Holder", &bone_row, &picked));
        let value = value_at(&world, &types, holder, "Hello.Holder", &grip).unwrap();
        assert_eq!(value.get("bone").and_then(toml::Value::as_str), Some("hand_r"));
        assert_eq!(target(&world, &types, holder, "Hello.Holder", &grip), Some(Target::Obj(arm)), "pings its Obj");
        assert_eq!(typed(&world, &FieldKind::Bone, Some(&value)), Value::Obj("Arm".into()));

        // Another Obj whose model has a hand keeps it; a bone its model lacks shows as named until another is picked.
        assert!(pick(&mut world, &types, holder, "Hello.Holder", &grip, &Pick::Obj(Some(other))));
        let value = value_at(&world, &types, holder, "Hello.Holder", &grip).unwrap();
        assert_eq!(value.get("bone").and_then(toml::Value::as_str), Some("hand_r"));
        let missing = bone_choice(&world, Some(other), Some("tail"));
        assert_eq!(missing, Value::Choice(3, vec!["None".into(), "Root".into(), "hand_r".into(), "tail".into()]));
        let none = Value::Choice(0, vec!["None".into(), "Root".into(), "hand_r".into()]);
        assert!(set(&mut world, &types, holder, "Hello.Holder", &bone_row, &none));
        let value = value_at(&world, &types, holder, "Hello.Holder", &bone_row);
        assert_eq!(value, Some(toml::Value::String(String::new())), "None names no bone");
    }
}
