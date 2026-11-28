//! How a Voxel Volume's voxels shine: a finish for a kind of ground or
//! paving ([`VoxelFinish`]), matte unless the volume gives it one. Every
//! colour of a volume's palette has a finish byte after its kinds
//! (`voxelFinishOf` in `shaders/voxels.slang`): 0 for matte, which takes no
//! glint of the sun or a lamp and reflects nothing; else how smooth in its
//! high four bits and how much it reflects in its low four. Water and glass
//! light themselves, and take none.

use super::{GROUND_COLORS, PALETTE_KINDS, VoxelMaterial, endless::GENERATED_COLORS};

/// Where a palette's finishes start, in its words: after its kinds, a byte
/// for each of the most colours a palette has, as many as the kinds' place
/// (`VOXEL_PALETTE_FINISHES` in `shaders/voxels.slang`).
pub(crate) const PALETTE_FINISHES: usize = PALETTE_KINDS + PALETTE_KINDS / 4;

/// How a kind of ground or paving shines: how rough it is, from 0 for a
/// mirror to 1, and how much of the sky and the sun it reflects, from 0 for
/// none to 1 for as much as polished stone does. Matte, reflecting nothing,
/// unless set: a polished paving, or snow packed to ice, is given its own.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct VoxelFinish {
    pub material: VoxelMaterial,
    pub roughness: f32,
    pub reflectivity: f32,
}

impl Default for VoxelFinish {
    fn default() -> Self {
        Self { material: VoxelMaterial::Flagstones, roughness: 0.3, reflectivity: 1.0 }
    }
}

impl VoxelFinish {
    /// Matte: no glint, nothing reflected.
    pub fn matte(material: VoxelMaterial) -> Self {
        Self { material, roughness: 1.0, reflectivity: 0.0 }
    }

    /// The finish byte the GPU reads: 0 where it reflects nothing.
    pub fn byte(&self) -> u8 {
        let reflects = (self.reflectivity.clamp(0.0, 1.0) * 15.0).round() as u8;
        let smooth = ((1.0 - self.roughness.clamp(0.0, 1.0)) * 15.0).round() as u8;
        if reflects == 0 { 0 } else { smooth << 4 | reflects }
    }
}

/// The places of a volume's palette `material`'s colours take: in every
/// volume the ground's own (its top and blades, and its dirt), in an
/// endless one also the shades a generator makes and the pavings'. None for
/// water, which shines as water.
fn places(material: VoxelMaterial, endless: bool) -> Vec<usize> {
    let generated = GROUND_COLORS.len();
    let paving = generated + GENERATED_COLORS.len();
    let range = |from: usize, count: usize| (from..from + count).collect::<Vec<_>>();
    match material {
        // The top, the blades, their tips and the stems.
        VoxelMaterial::Grass => vec![0, 2, 3, 4, 5, 6, 11],
        VoxelMaterial::Dirt => vec![1],
        _ if !endless => Vec::new(),
        VoxelMaterial::Rock => range(generated, 3),
        VoxelMaterial::Sand => range(generated + 3, 2),
        VoxelMaterial::Snow => range(generated + 5, 2),
        VoxelMaterial::Gravel => range(generated + 7, 2),
        VoxelMaterial::Water => Vec::new(),
        paved => range(paving + (paved as usize - VoxelMaterial::Cobbles as usize) * 4, 4),
    }
}

/// The finish bytes of a palette of `colours` colours, a byte a place: 0
/// for matte, the volume's `finishes` given to their materials' places.
pub(crate) fn finish_bytes(colours: usize, finishes: &[VoxelFinish], endless: bool) -> Vec<u8> {
    let mut bytes = vec![0u8; colours];
    for finish in finishes {
        for place in places(finish.material, endless) {
            if let Some(byte) = bytes.get_mut(place) {
                *byte = finish.byte();
            }
        }
    }
    bytes
}

/// Puts `bytes` after a palette's kinds in `words`, four to a word.
pub(crate) fn add_finishes(words: &mut Vec<u32>, bytes: &[u8]) {
    debug_assert!(words.len() <= PALETTE_FINISHES, "the kinds run into the finishes");
    words.resize(PALETTE_FINISHES, 0);
    words.extend(bytes.chunks(4).map(|four| four.iter().rev().fold(0, |word, &byte| word << 8 | u32::from(byte))));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_voxel_is_matte_unless_its_material_is_given_a_finish() {
        assert!(finish_bytes(60, &[], true).iter().all(|&byte| byte == 0));
        let polished = VoxelFinish { material: VoxelMaterial::Flagstones, roughness: 0.2, reflectivity: 1.0 };
        let bytes = finish_bytes(60, &[polished], true);
        let flagstones = GROUND_COLORS.len() + GENERATED_COLORS.len() + 4;
        for (place, &byte) in bytes.iter().enumerate() {
            let one = (flagstones..flagstones + 4).contains(&place);
            assert_eq!(byte != 0, one, "place {place}");
        }
        assert_eq!(bytes[flagstones], 12 << 4 | 15);
        // Reflecting nothing is matte however smooth; water is never given one.
        assert_eq!(VoxelFinish { reflectivity: 0.0, roughness: 0.0, ..polished }.byte(), 0);
        let water = VoxelFinish { material: VoxelMaterial::Water, ..polished };
        assert!(finish_bytes(60, &[water], true).iter().all(|&byte| byte == 0));
        // A volume of a set size has the ground's colours alone.
        let rock = VoxelFinish { material: VoxelMaterial::Rock, ..polished };
        assert!(finish_bytes(30, &[rock], false).iter().all(|&byte| byte == 0));
    }

    #[test]
    fn finishes_follow_the_kinds_four_to_a_word() {
        let mut words = vec![7u32; 10];
        add_finishes(&mut words, &[1, 2, 3, 4, 5]);
        assert_eq!(words.len(), PALETTE_FINISHES + 2);
        assert_eq!(words[PALETTE_FINISHES], 0x0403_0201);
        assert_eq!(words[PALETTE_FINISHES + 1], 5);
    }
}
