//! The Obj model on top of the ECS.
//!
//! An Obj is an entity with a [`Name`] and a [`Transform`]; script
//! behaviours attach to it and are driven by the [`Lifecycle`], which
//! guarantees Awake → OnEnable → Start ordering.

mod dimensions;
mod hierarchy;
mod layers;
mod lifecycle;
mod obj;
mod origin;
mod path;
pub mod plants;
mod switches;

pub use dimensions::{
    CurrentDimension, DimensionId, Dimensioned, InDimension, dimension_of, put_in_dimension, set_dimension,
};
pub use hierarchy::{Parent, WorldTransform, propagate_transforms, world_matrix};
pub use layers::{LAYER_COUNT, Layer, Layers};
pub use lifecycle::{Adopted, BehaviourHandle, BehaviourHost, Callbacks, Lifecycle, Phase, Registration, Request};
pub use origin::{
    DimensionOrigins, WorldOrigin, forget_dimension, move_dimension, move_objs, place_at_level, place_in_dimension, see_from,
};
pub use path::{Path, PathPoint, PathSample};
pub use plants::{CutPlants, Plant, PlantSet, Plants, Trunk};
pub use obj::{
    AttachedBehaviour, BehaviourSpec, Behaviours, Destroying, EditorOnly, Hidden, InstanceMarker, Name, Placement,
    SceneComponents, ScenePersistence, Transform, register_obj_components,
};
pub use switches::{
    Inactive, OffComponents, Switch, Switched, inactive_objs, is_active, is_active_self, is_component_on, is_on,
    set_active, set_component_on,
};
