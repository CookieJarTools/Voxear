---
order: 1
---

An animation clip is part of the model file that holds it, as its meshes and materials are. Open a model out in the Project panel and its clips are listed under it, each with a play mark. Drag one onto a clip field, or pick it from the field's list. A field shows the clip with its file, as `Walk_Loop · Walks`, and the scene keeps it as `Models/Walks.glb#clip:Walk_Loop`.

Clips come from glTF and FBX files. A file needs no mesh to hold clips: an animation pack of nothing but clips works, and its clips play on any character with the same rig, or on any humanoid.

## Clip settings

Select a model file and its import settings in the Inspector have a **Clips** section, a row for each clip:

- **Motion**: how the clip moves the character.
  - **Auto**: by its root bone when the root travels, else by its feet, for a loop made to stay in place.
  - **From Root**: by its root bone.
  - **From Feet**: by how fast its planted foot slides back.
  - **Set**: at the **Direction** and **Speed** given, for a clip that stays in place: Direction in degrees, 0 ahead, 90 to the right, 180 back, and Speed in metres a second. With Root Motion on, a Set clip moves the character at exactly that.
- **Loop**: **Auto** loops a clip whose last frame is its first; **On** and **Off** say so whatever the clip.

Press **Apply** to keep them. They are kept in the model's `.meta` file.

## The same rig

A clip plays on a character other than the one it was made with when the two share a rig: bones of the same names, standing the same way at rest. The clip is matched to the character's bones by name, and a bone the clip does not have stays at rest. The rest depends on whose body the clip was made for:

- **The character's own**, as when a pack keeps each animation in a file of its own: every bone turns and moves just as the clip has it, down to the feathers drawn in under a folded wing.
- **Another body**, as a taller person's: each bone turns as the clip has it, and the character keeps its own bone lengths. The hips, and the bone at the top that carries them, travel as the clip has them, scaled to the character's height.

There is nothing to set. The two count as one body when at least half of the bones they share are of the same length, to a thousandth, and their legs are as long, and for a person their arms too.

Packs often save their model with one way up and its clips with another, which gives the same bones axes turned a quarter round. The clips are turned to match, so nothing needs changing in either file.

## Humanoids named otherwise

A clip made for one humanoid plays on another whose rig names its bones otherwise, as `DEF-thigh.L` against `thigh_l`. When the clip has no bones named as the character's hips, head and hands, both rigs are read as humanoids instead:

- the hips, the spine, the neck and the head;
- each arm, from the collarbone down to the first three bones of each finger;
- each leg, from the thigh down to the toes.

Each of the character's bones then turns as its part turns in the clip. A rig whose bones stand otherwise at rest, or whose spine has more or fewer bones, plays the clip all the same. The hips travel as far as the character's legs are long.

The parts are found by the names most rigs give them:

| Part | Found by |
| --- | --- |
| Hips | `hips` or `pelvis` |
| Head | `head`, with `neck` above it when the rig has one |
| Collarbone | `clavicle` or `shoulder` |
| Arm | `hand`, and the two bones above it, passing over twist bones |
| Fingers | `thumb`, `index`, `middle`, `ring`, and `pinky` or `little` |
| Leg | `foot`, and the two bones above it |
| Toes | `toe` or `ball` |

Each side's bones carry their side in the name, as `Left`, `.L`, `_l` or `L_`. Any other bone, such as a cape, a tail or a gun's carrier, plays when both rigs name it alike, and otherwise stays at rest.

## Where clips play

- An [[Animator]] plays one clip.
- A [[Motion Sets|Motion Set]] gathers the clips a character walks, crouches and jumps with, and its [[Actions]].
