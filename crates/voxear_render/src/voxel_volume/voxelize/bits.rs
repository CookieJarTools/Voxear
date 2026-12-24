//! What gaps cut off a print: a tuft that hangs from a tail by a few thin
//! hairs, or a crumb at the edge of a feather.

/// Fewer voxels than this that touch nothing else are a crumb.
const CRUMB: usize = 8;

/// Joins what gaps have parted and takes out the crumbs left. `kind` is each
/// voxel's, 0 where there is none, and `gaps` are the voxels of the skin
/// taken out for being see-through: one that touches two bits not joined any
/// other way is put back.
pub(super) fn tidy(kind: &mut [u8], gaps: &[usize], size: [u32; 3]) {
    let (mut bits, count) = bits_of(kind, size);
    if count < 2 {
        return;
    }
    let mut joined: Vec<u32> = (0..=count).collect();
    for &gap in gaps {
        let mut touched: Vec<u32> = round(gap, size).map(|at| root(&mut joined, bits[at])).collect();
        touched.retain(|&bit| bit != 0);
        touched.sort_unstable();
        touched.dedup();
        let &[first, _, ..] = &touched[..] else {
            continue;
        };
        touched.iter().for_each(|&bit| joined[bit as usize] = first);
        kind[gap] = 1;
        bits[gap] = first;
    }
    let mut many = vec![0; joined.len()];
    bits.iter_mut().for_each(|bit| {
        *bit = root(&mut joined, *bit);
        many[*bit as usize] += 1;
    });
    kind.iter_mut().zip(&bits).filter(|(_, bit)| many[**bit as usize] < CRUMB).for_each(|(kind, _)| *kind = 0);
}

/// Which bit each voxel is of, from 1 up, 0 where there is none, and how
/// many bits there are. Voxels that touch at an edge or a corner are of one.
fn bits_of(kind: &[u8], size: [u32; 3]) -> (Vec<u32>, u32) {
    let (mut bits, mut count, mut next) = (vec![0; kind.len()], 0, Vec::new());
    for start in 0..kind.len() {
        if kind[start] == 0 || bits[start] != 0 {
            continue;
        }
        count += 1;
        bits[start] = count;
        next.push(start);
        while let Some(at) = next.pop() {
            for near in round(at, size) {
                if kind[near] != 0 && bits[near] == 0 {
                    bits[near] = count;
                    next.push(near);
                }
            }
        }
    }
    (bits, count)
}

/// The bit that `bit` has been joined to.
fn root(joined: &mut [u32], mut bit: u32) -> u32 {
    while joined[bit as usize] != bit {
        joined[bit as usize] = joined[joined[bit as usize] as usize];
        bit = joined[bit as usize];
    }
    bit
}

/// The voxels round one, itself among them, edges and corners counted as
/// sides.
pub(super) fn round(at: usize, size: [u32; 3]) -> impl Iterator<Item = usize> {
    let [sx, sy, sz] = size.map(|side| side as i64);
    let at = at as i64;
    let (x, y, z) = (at % sx, at / sx % sy, at / (sx * sy));
    (0..27).filter_map(move |near| {
        let (x, y, z) = (x + near % 3 - 1, y + near / 3 % 3 - 1, z + near / 9 - 1);
        let within = (0..sx).contains(&x) && (0..sy).contains(&y) && (0..sz).contains(&z);
        within.then(|| (x + sx * (y + sy * z)) as usize)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Voxels in a row, `#` each and `-` one taken out as a gap, tidied.
    fn tidied(row: &str) -> String {
        let mut kind: Vec<u8> = row.bytes().map(|voxel| u8::from(voxel == b'#')).collect();
        let gaps: Vec<usize> = (0..row.len()).filter(|&at| row.as_bytes()[at] == b'-').collect();
        tidy(&mut kind, &gaps, [row.len() as u32, 1, 1]);
        kind.iter().map(|&kind| if kind == 0 { '.' } else { '#' }).collect()
    }

    #[test]
    fn a_bit_that_hangs_by_a_see_through_voxel_is_joined() {
        assert_eq!(tidied("--##########-###--"), "..##############..");
        assert_eq!(tidied("##########-##-########"), "######################");
    }

    #[test]
    fn a_crumb_that_touches_nothing_is_taken_out() {
        assert_eq!(tidied("##########--###-"), "##########......");
        assert_eq!(tidied("##########..########"), "##########..########", "too large for a crumb");
        assert_eq!(tidied("###---"), "###...", "all there is");
    }
}
