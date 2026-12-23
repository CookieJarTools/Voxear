//! A small skinned, animated glTF made in code, for the tests of box models
//! made from models.

/// A bar a metre tall and a fifth of one square, one closed skin of three
/// rings of corners: the lowest all Leg's, the middle half Leg's and half
/// Body's, the highest all Body's, as a skin is weighted across a joint;
/// both bones pivoted half way up. With a clip a second long, Kick, that
/// swings Leg forward a quarter turn about X. As a glTF and its buffer.
pub fn bar() -> (String, Vec<u8>) {
    let mut bytes: Vec<u8> = Vec::new();
    let mut put = |values: &[f32]| values.iter().for_each(|value| bytes.extend(value.to_le_bytes()));
    // Rings of four corners at the foot, half way up and at the top.
    let corners = [(-0.1, -0.1), (0.1, -0.1), (0.1, 0.1), (-0.1, 0.1)];
    let positions: Vec<f32> =
        [0.0, 0.5, 1.0].into_iter().flat_map(|y| corners.into_iter().flat_map(move |(x, z)| [x, y, z])).collect();
    put(&positions);
    // How much each ring is Leg's, joint 1, and Body's, joint 0.
    let weights: Vec<f32> =
        [1.0, 0.5, 0.0].into_iter().flat_map(|leg| (0..4).flat_map(move |_| [leg, 1.0 - leg, 0.0, 0.0])).collect();
    put(&weights);
    let half = std::f32::consts::FRAC_1_SQRT_2;
    put(&[0.0, 1.0]);
    put(&[0.0, 0.0, 0.0, 1.0, -half, 0.0, 0.0, half]);
    // Both joints were bound half a metre up.
    let unbind = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, -0.5, 0.0, 1.0];
    put(&unbind);
    put(&unbind);
    let joints_at = bytes.len();
    for _ in 0..12 {
        for value in [1u16, 0, 0, 0] {
            bytes.extend(value.to_le_bytes());
        }
    }
    let indices_at = bytes.len();
    let mut indices: Vec<u16> = vec![0, 1, 2, 0, 2, 3, 8, 9, 10, 8, 10, 11];
    for ring in [0u16, 4] {
        for a in 0..4u16 {
            let b = (a + 1) % 4;
            indices.extend([ring + a, ring + b, ring + 4 + b, ring + a, ring + 4 + b, ring + 4 + a]);
        }
    }
    indices.iter().for_each(|index| bytes.extend(index.to_le_bytes()));
    let gltf = format!(
        r#"{{
  "asset": {{ "version": "2.0" }},
  "buffers": [{{ "uri": "Bar.bin", "byteLength": {length} }}],
  "bufferViews": [
    {{ "buffer": 0, "byteOffset": 0, "byteLength": 144 }},
    {{ "buffer": 0, "byteOffset": 144, "byteLength": 192 }},
    {{ "buffer": 0, "byteOffset": 336, "byteLength": 8 }},
    {{ "buffer": 0, "byteOffset": 344, "byteLength": 32 }},
    {{ "buffer": 0, "byteOffset": 376, "byteLength": 128 }},
    {{ "buffer": 0, "byteOffset": {joints_at}, "byteLength": 96 }},
    {{ "buffer": 0, "byteOffset": {indices_at}, "byteLength": 120 }}
  ],
  "accessors": [
    {{ "bufferView": 0, "componentType": 5126, "count": 12, "type": "VEC3", "min": [-0.1, 0, -0.1], "max": [0.1, 1, 0.1] }},
    {{ "bufferView": 1, "componentType": 5126, "count": 12, "type": "VEC4" }},
    {{ "bufferView": 2, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0], "max": [1] }},
    {{ "bufferView": 3, "componentType": 5126, "count": 2, "type": "VEC4" }},
    {{ "bufferView": 4, "componentType": 5126, "count": 2, "type": "MAT4" }},
    {{ "bufferView": 5, "componentType": 5123, "count": 12, "type": "VEC4" }},
    {{ "bufferView": 6, "componentType": 5123, "count": 60, "type": "SCALAR" }}
  ],
  "meshes": [{{ "primitives": [{{ "attributes": {{ "POSITION": 0, "JOINTS_0": 5, "WEIGHTS_0": 1 }}, "indices": 6 }}] }}],
  "skins": [{{ "joints": [1, 2], "inverseBindMatrices": 4 }}],
  "nodes": [
    {{ "name": "Bar", "mesh": 0, "skin": 0 }},
    {{ "name": "Body", "translation": [0, 0.5, 0], "children": [2] }},
    {{ "name": "Leg" }}
  ],
  "animations": [{{
    "name": "Kick",
    "samplers": [{{ "input": 2, "output": 3 }}],
    "channels": [{{ "sampler": 0, "target": {{ "node": 2, "path": "rotation" }} }}]
  }}],
  "scenes": [{{ "nodes": [0, 1] }}]
}}"#,
        length = bytes.len(),
    );
    (gltf, bytes)
}

/// [`bar`] with two other shapes, which move its top ring: Tall, a quarter
/// of a metre up, and Fat, a fifth of one along X.
#[allow(dead_code)]
pub fn shaped_bar() -> (String, Vec<u8>) {
    let (gltf, mut bin) = bar();
    let shapes_at = bin.len();
    for by in [[0.0f32, 0.25, 0.0], [0.2, 0.0, 0.0]] {
        for point in 0..12 {
            let by = if point >= 8 { by } else { [0.0; 3] };
            by.iter().for_each(|value| bin.extend(value.to_le_bytes()));
        }
    }
    let view = |at: usize| format!("{{ \"buffer\": 0, \"byteOffset\": {at}, \"byteLength\": 144 }}");
    let accessor = |view: usize, max: &str| {
        format!("{{ \"bufferView\": {view}, \"componentType\": 5126, \"count\": 12, \"type\": \"VEC3\", \"min\": [0, 0, 0], \"max\": {max} }}")
    };
    let views = format!("\"byteLength\": 120 }},\n{},\n{}", view(shapes_at), view(shapes_at + 144));
    let accessors =
        format!("\"count\": 60, \"type\": \"SCALAR\" }},\n{},\n{}", accessor(7, "[0, 0.25, 0]"), accessor(8, "[0.2, 0, 0]"));
    let gltf = gltf
        .replace(&format!("\"byteLength\": {shapes_at}"), &format!("\"byteLength\": {}", bin.len()))
        .replace("\"byteLength\": 120 }", &views)
        .replace("\"count\": 60, \"type\": \"SCALAR\" }", &accessors)
        .replace("\"indices\": 6 }] }]", "\"indices\": 6, \"targets\": [{ \"POSITION\": 7 }, { \"POSITION\": 8 }] }], \"extras\": { \"targetNames\": [\"Tall\", \"Fat\"] } }]");
    (gltf, bin)
}

/// `gltf`, the bar, with a material on its mesh, black as a file's is when its picture was left out of it.
#[allow(dead_code)]
pub fn painted(gltf: &str) -> String {
    gltf.replace("\"indices\": 6", "\"indices\": 6, \"material\": 0")
        .replace("\"meshes\": [", "\"materials\": [{ \"name\": \"Coat\", \"pbrMetallicRoughness\": { \"baseColorFactor\": [0, 0, 0, 1] } }],\n  \"meshes\": [")
}
