//! Work moved to the vertex stage: what a surface works out from its UV and
//! places by adding, taking away and scaling by values the same all over a
//! draw changes across a triangle as a straight line does, so worked out at
//! the triangle's three corners and carried between them it is the same at
//! every pixel. The roots of such work that the rest of the surface reads,
//! a tiled UV or a place scaled into a pattern's, are worked out by the
//! shader's `varying` function once a vertex and read from
//! `input.varying` by `surface`, four numbers at most, the costliest first.

use crate::{
    cost,
    ir::{Binary, Given, Op, Program, Rate, Ternary, Unary, ValueId},
    nodes::Input,
    types::Ty,
};

/// How many numbers a vertex hands its surface.
pub const VARYING_NUMBERS: usize = 4;

/// The steps of a surface's `program` to work out once a vertex, each with
/// how `surface` reads it from `input.varying`, in the order they are
/// packed.
pub fn roots(program: &Program) -> Vec<(ValueId, String)> {
    let count = program.steps.len();
    let mut straight = vec![false; count];
    for (index, step) in program.steps.iter().enumerate() {
        straight[index] = is_straight(program, index, &straight) && step.ty != Ty::Bool;
    }
    // What each straight step takes to work out, with the straight work under it.
    let mut work = vec![0u32; count];
    for (index, step) in program.steps.iter().enumerate() {
        let below: u32 = step.args.iter().filter(|arg| straight[arg.0 as usize]).map(|arg| work[arg.0 as usize]).sum();
        work[index] = cost::of(step, program).0 + below;
    }
    // Read where it cannot go: by work that does not change in a straight line, or by an output.
    let mut read_bent = vec![false; count];
    for step in &program.steps {
        let bent = !step.args.is_empty() && !straight_step(program, step, &straight);
        for arg in step.args.iter().filter(|_| bent) {
            read_bent[arg.0 as usize] = true;
        }
    }
    for (_, id) in &program.outputs {
        read_bent[id.0 as usize] = true;
    }
    let mut picked: Vec<(u32, ValueId)> = program
        .steps
        .iter()
        .enumerate()
        .filter(|(index, step)| {
            straight[*index]
                && step.rate == Rate::Varying
                && read_bent[*index]
                && work[*index] > 0
                && !matches!(step.op, Op::Given(_))
        })
        .map(|(index, _)| (work[index], ValueId(index as u32)))
        .collect();
    picked.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut used = 0;
    let mut roots = Vec::new();
    for (_, id) in picked {
        let width = program.step(id).ty.width();
        if used + width > VARYING_NUMBERS {
            continue;
        }
        let fields: String = "xyzw"[used..used + width].into();
        roots.push((id, format!("input.varying.{fields}")));
        used += width;
    }
    roots
}

/// Whether step `index` can be worked out at a vertex and changes across a
/// triangle as a straight line does, its inputs as `straight` has them.
fn is_straight(program: &Program, index: usize, straight: &[bool]) -> bool {
    let step = &program.steps[index];
    let args_straight = step.args.iter().all(|arg| straight[arg.0 as usize]);
    match &step.op {
        Op::Const(_) | Op::Property(_) => true,
        // What a vertex is given as the pixel is, and the same all over a draw.
        Op::Given(Given::Input(input)) => {
            matches!(input, Input::Uv | Input::Position | Input::ObjectPosition | Input::LevelPosition | Input::Time)
        }
        Op::Given(_) | Op::Sample(_) | Op::Call(_) | Op::CallOut(_) => false,
        _ => args_straight && straight_step(program, step, straight),
    }
}

/// Whether a step of straight inputs is straight itself: adding, taking
/// away, scaling by what is the same all over a draw, and picking or
/// putting numbers together.
fn straight_step(program: &Program, step: &crate::ir::Step, straight: &[bool]) -> bool {
    if !step.args.iter().all(|arg| straight[arg.0 as usize]) {
        return false;
    }
    if step.rate < Rate::Varying {
        return !matches!(step.op, Op::Sample(_) | Op::Call(_) | Op::CallOut(_));
    }
    let even = |n: usize| step.args.get(n).is_some_and(|arg| program.step(*arg).rate < Rate::Varying);
    match &step.op {
        Op::Unary(Unary::Negate) | Op::Construct | Op::Swizzle(_) => true,
        Op::Binary(Binary::Add | Binary::Sub) => true,
        Op::Binary(Binary::Mul | Binary::Dot | Binary::Cross) => even(0) || even(1),
        Op::Binary(Binary::Div) => even(1),
        Op::Ternary(Ternary::Lerp) => even(2),
        _ => false,
    }
}
