//! Blend shapes: a mesh's other shapes, each how far its vertices move, and
//! how their normals turn, at full weight; an Obj's `BlendShapes` say how
//! much of each it wears. Skinning adds them to the vertices before their
//! bones move them (`shaders/skinning.slang`), so a part with shapes is
//! always skinned into posed vertices of its own.
//!
//! On the GPU, a mesh's shapes are one block of words in `Assets`' pool,
//! the same block the cooked file keeps: for each vertex, where its moves
//! start, counted from the block's start, then one past the last vertex's;
//! then the moves, `SHAPE_MOVE_WORDS` each: the shape, the move, and the
//! turn of the normal. Only vertices a shape moves have one.

use std::collections::BTreeMap;

use voxear_core::math::Vec3;
use voxear_ecs::Component;

/// A word for the shape, three for the move and three for the normal's turn,
/// and one spare.
pub const SHAPE_MOVE_WORDS: usize = 8;
/// A move smaller than this, in metres, and a turn of the normal as small,
/// is no move at all.
const NO_MOVE: f32 = 1e-6;

/// One of a mesh's shapes: by its name, how far each of the mesh's vertices
/// moves at full weight, and how its normal turns; one of each for each
/// vertex.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BlendShape {
    pub name: String,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
}

impl BlendShape {
    /// A shape that moves no vertex of `count`.
    pub fn still(name: impl Into<String>, count: usize) -> Self {
        Self { name: name.into(), positions: vec![[0.0; 3]; count], normals: vec![[0.0; 3]; count] }
    }
}

/// How much of each of its meshes' shapes an Obj wears, by the shapes'
/// names, 0 for none and 1 for all of it; a shape not named is not worn.
/// Animators set the weights their clips key; scripts and the Inspector set
/// any. Each mesh that has a shape of the name wears it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BlendShapes {
    pub weights: BTreeMap<String, f32>,
}

impl Component for BlendShapes {}

impl BlendShapes {
    /// How much of the shape `name` is worn.
    pub fn weight(&self, name: &str) -> f32 {
        self.weights.get(name).copied().unwrap_or(0.0)
    }

    /// Sets how much of the shape `name` is worn; none takes it off.
    pub fn set(&mut self, name: &str, weight: f32) {
        match weight == 0.0 {
            true => self.weights.remove(name),
            false => self.weights.insert(name.to_string(), weight),
        };
    }

    /// Whether any shape is worn at all.
    pub fn any(&self) -> bool {
        self.weights.values().any(|&weight| weight != 0.0)
    }
}

/// The block of words a mesh of `count` vertices keeps its shapes in on the
/// GPU, as the module says; empty for a mesh without any.
pub fn pack(shapes: &[BlendShape], count: usize) -> Vec<u32> {
    if shapes.is_empty() {
        return Vec::new();
    }
    let mut moves: Vec<Vec<u32>> = vec![Vec::new(); count];
    for (index, shape) in shapes.iter().enumerate() {
        for (vertex, moved) in moves.iter_mut().enumerate() {
            let position = shape.positions.get(vertex).copied().unwrap_or_default();
            let normal = shape.normals.get(vertex).copied().unwrap_or_default();
            if Vec3::from(position).abs().max_element() < NO_MOVE && Vec3::from(normal).abs().max_element() < NO_MOVE {
                continue;
            }
            moved.push(index as u32);
            moved.extend(position.iter().chain(&normal).map(|v| v.to_bits()));
            moved.push(0);
        }
    }
    let mut block = Vec::with_capacity(count + 1 + moves.iter().map(Vec::len).sum::<usize>());
    let mut at = (count + 1) as u32;
    for moved in &moves {
        block.push(at);
        at += moved.len() as u32;
    }
    block.push(at);
    moves.iter().for_each(|moved| block.extend(moved));
    block
}

#[cfg(test)]
/// The shapes a block packs back, as many as `names`, for a mesh of `count`
/// vertices; `None` for a block that does not hold together.
pub fn unpack(block: &[u32], names: &[String], count: usize) -> Option<Vec<BlendShape>> {
    let mut shapes: Vec<BlendShape> = names.iter().map(|name| BlendShape::still(name.clone(), count)).collect();
    if names.is_empty() {
        return Some(shapes);
    }
    for vertex in 0..count {
        let (from, to) = (*block.get(vertex)? as usize, *block.get(vertex + 1)? as usize);
        for one in block.get(from..to)?.chunks_exact(SHAPE_MOVE_WORDS) {
            let shape = shapes.get_mut(one[0] as usize)?;
            let float = |i: usize| f32::from_bits(one[i]);
            shape.positions[vertex] = [float(1), float(2), float(3)];
            shape.normals[vertex] = [float(4), float(5), float(6)];
        }
    }
    Some(shapes)
}

/// A mesh's shapes after its vertices were made again, each new one from
/// the old one `from` names.
pub(crate) fn carried(shapes: &[BlendShape], from: &[u32]) -> Vec<BlendShape> {
    let take = |values: &[[f32; 3]]| -> Vec<[f32; 3]> {
        from.iter().map(|&old| values.get(old as usize).copied().unwrap_or_default()).collect()
    };
    let carry = |shape: &BlendShape| BlendShape {
        name: shape.name.clone(),
        positions: take(&shape.positions),
        normals: take(&shape.normals),
    };
    shapes.iter().map(carry).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn smile() -> Vec<BlendShape> {
        let mut smile = BlendShape::still("Smile", 4);
        smile.positions[1] = [0.0, 0.01, 0.0];
        smile.positions[3] = [0.02, 0.0, 0.0];
        smile.normals[3] = [0.0, 0.0, 0.1];
        let mut blink = BlendShape::still("Blink", 4);
        blink.positions[1] = [0.0, -0.005, 0.0];
        vec![smile, blink]
    }

    #[test]
    fn a_block_keeps_only_the_vertices_a_shape_moves_and_unpacks_the_same() {
        let shapes = smile();
        let block = pack(&shapes, 4);
        // Five starts, then vertex 1's two moves and vertex 3's one.
        assert_eq!(block.len(), 5 + 3 * SHAPE_MOVE_WORDS);
        assert_eq!(&block[..5], &[5, 5, 5 + 16, 5 + 16, 5 + 24]);
        let names: Vec<String> = shapes.iter().map(|shape| shape.name.clone()).collect();
        assert_eq!(unpack(&block, &names, 4), Some(shapes));
        assert!(pack(&[], 4).is_empty(), "no shapes, no block");
    }

    #[test]
    fn shapes_follow_their_vertices_when_the_vertices_are_made_again() {
        let moved = carried(&smile(), &[3, 3, 1, 0]);
        assert_eq!(moved[0].positions, vec![[0.02, 0.0, 0.0], [0.02, 0.0, 0.0], [0.0, 0.01, 0.0], [0.0; 3]]);
        assert_eq!(moved[1].positions[2], [0.0, -0.005, 0.0]);
    }

    #[test]
    fn a_weight_of_none_takes_a_shape_off() {
        let mut worn = BlendShapes::default();
        worn.set("Smile", 0.5);
        assert!(worn.any());
        assert_eq!(worn.weight("Smile"), 0.5);
        worn.set("Smile", 0.0);
        assert!(!worn.any() && worn.weights.is_empty());
    }
}
