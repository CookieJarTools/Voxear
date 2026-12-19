---
order: 17
---

A **Block World** is ground made of blocks: a cube each, of any of the project's [[Blocks|blocks]], grass, dirt, stone or anything you make, from big blocks to build with down to small ones to sculpt with. It reaches from its Obj's position along +X, +Y and +Z, and only the Obj's position places it.

## Making a world of blocks

Select an Obj and pick **Add Component ▸ Terrain ▸ Block World**. It starts as flat ground 64 blocks a side and 8 up, grass over three layers of dirt over stone, on a new asset of its own in the project's **Blocks** folder, named for its Obj: `Blocks/Ground.blockworld`. Its grass, dirt and stone are the project's blocks of those names, `Blocks/Grass.block` and the rest, made the first time a world wants them, and its brush starts with the grass. Every Block World that picks the same asset has the same blocks.

Along the top of the Block World in the Inspector are its tools: **Build**, the brush and the block it builds with, and **Settings**:

| Setting | What it does |
| --- | --- |
| Data | The `.blockworld` asset its blocks are |
| Block size | How many metres a block is a side, from 0.1 to 10: smaller blocks make the same world finer, not smaller (see below) |
| Smooth | Whether its surface runs smoothly between its blocks rather than as cubes: a [[Voxel Terrain]] |
| Voxels | How many small cubes each cube's faces are drawn as made of, along a block's side: 0 for plain faces, 8 or 16 for a world built of small cubes (see [Faces of small cubes](#faces-of-small-cubes)) |
| Relief | With Voxels, how many small cubes deep the deepest of them are sunk into a face, from 0 to 4 in halves |
| Lighting | **Block Light**, lit by the light kept for each block, dark in caves and the same under every look; or **Scene**, lit as the rest of the scene is, by the GI's probes (see [[Block Light]]) |
| Light color, Light strength | With Block Light, the colour of the light the world's blocks give and how bright it is |
| Ground | **Flat**, or **Generated** by a world generator (see below) |
| Ground size | How many blocks its ground reaches along X and Z |
| Ground height | With flat ground, how many blocks high it is |
| Top block, Under block, Base block | The blocks its ground is made of, each picked from the project's blocks: its top, the layers under that, and the rest. None for air |
| Under depth | How many layers of the under block there are |
| Cast shadows | Whether its blocks cast shadows, the sun's and lamps' |

A change to its ground makes its blocks again at once, what you built on it kept. Each change is one step to undo, and is written to the asset when you save the level.

Changing **Block size** keeps the world as it is in metres and makes it again from blocks of the new size. Its ground stays as wide, as high and as deep, so the rows counted in blocks (Ground size, Ground height, Under depth, Lowest block, a block's cover Depth) are counted again: halve the block size and each doubles. What you built stays where it was: a wall a metre thick is two blocks thick at half the size, and in a Voxel Terrain the ground's surface stays where it lay. Going to larger blocks loses what was finer than they are. A block is 0.1 m a side at the smallest and 10 m at the largest, and flat ground is at most 4096 blocks a side, which can keep its blocks larger still. Dragging a number by its label, as Block size or Ground size, shows the number as you drag and makes the world again once you let go. A large world, such as one of small blocks, is made again in the background: the Inspector shows the new numbers at once, and the Scene view shows the world as it was until the new one is ready, after a second or two. Undo takes it back in one step; undoing before it is ready lets the change go.

Its blocks are made from its ground as it loads, the same on every machine. What you built since is kept beside the `.blockworld` in a `.blocks` file of the same name, holding only the chunks you changed, each as its changed blocks in runs of one block along its rows, or whole once that is smaller: a house on a field takes a few hundred bytes, and a town of two and a half million blocks built by hand about 40 KB. The same few bytes go to players who join a game. Keep the two together when you move or copy them. A built game ships both.

## Generated ground

With **Ground** set to **Generated**, a [[Generating Terrain|world generator]] makes the ground: the same mountains, coasts and climate a terrain's Generate layer lays, a column of blocks at a time. Each column rises as high as the generator's ground there, its top the top block, the under block below that, and the base block the rest.

| Setting | What it does |
| --- | --- |
| Generator | The `.worldgen` its ground comes from |
| Offset | Where its corner is in the generator's world, in metres |
| Lowest block | How far down its ground goes, in blocks from its corner: below that is air |
| Floor | Whether its lowest blocks are a [[Block Worlds#The floor|floor]] nothing digs through or falls past, and of which **Floor block**, how many **Floor depth** deep. On, two deep of the base block, unless you change it |
| Overhangs | How far its steep ground is pushed in and out, in metres, so cliffs lean, bulge and overhang |
| Caves | How much of the ground below is hollowed out, from 0 for none to 1: long tunnels, and chambers here and there; and over 0, a [[Caves|Cave Network]] of great halls joined by wide tunnels further down, with ways up and mouths in the hillsides |
| Rivers | Whether rivers, lakes and waterfalls run down the ground, where its generator makes no water of its own, as a generator written before generators had rivers does. On for ground newly generated; a [[Generator Nodes#Rivers|Rivers]] node over the generator's ground |
| Biome size | How far apart its biomes' [[Biomes#Biome regions|regions]] are, in metres: each region is one biome through, with no specks of another. Nothing for each place to take the biome its own climate is nearest, as worlds made before regions do. 768 m for ground newly generated |
| Levels | Whether its land lies in [[Block Worlds#Levels|levels]]: areas at a few set heights, sheer walls between. Its settings follow when it is on |
| Land from | How far from where the world starts, in metres, its biomes' [[Biomes#Land|land]] starts to rise: the ground nearer is the generator's own, so a level built there keeps its ground. Past it the land rises over as far again. 0 for none |
| Slabs | Whether the ground's top is laid in half blocks, so slopes rise half a block at a time (see [[Block Worlds#Half steps|Half steps]]). On for ground newly generated |
| Sea block | The block the air below the generator's sea level is filled with, one that is [[Block Worlds#Water|water]]; None for none |
| Biomes | The [[Biomes|biomes]] its ground has: each place takes its top, under and deep blocks from the biome it is |

Overhangs push cliffs and leave hillsides alone: ground steeper than about 30° is pushed a little, and ground steeper than about 45° by the whole amount. The bulges are about 14 m across, so the ground hangs over open air once Overhangs is 9 m or so; under that, cliffs lean and bulge. The far rings of a world without end, whose blocks are too large to hold a bulge, are left unpushed.

The ground's layers follow the pushed ground. The top block is whatever has open air over it, with the under block below, counted down each column, so the under block never shows through where the ground was pushed out. Under an overhang the count starts again on the ground below, and the overhang's underside has no top block.

Caves keep three blocks under the surface whole, so they open onto it only where a slope cuts into them. The sea fills only the open air over the ground: caves under it stay dry.

Where a cave or a passage cuts under ground that leans out over it, the rock left hanging in the air is cleared: no piece of ground of 256 blocks or fewer stands loose, joined to nothing. Larger ground standing apart, an island in the sky or a slab of rock, is there on purpose and stays. A piece reaching into the chunk column beside is followed on there, so each column clears it alike.

### Levels

With **Levels** on, the land climbs in escarpments instead of on the generator's own hills and mountains: long, gentle slopes rising one way, now and then ending in a sheer wall of rock. You can walk up a grassy slope for a kilometre or two and come to an edge, with the next slope's foot below; coming the other way, the wall stands across your way. The walls wind for kilometres, all facing much the same way, cut back by gullies between buttresses, with rubble and woods at their feet. Most of an escarpment fades away into slope, and no wall stands more than 55 m tall: however far apart the levels are, the rest of the climb is in the broad slopes. Most of the land lies low, in wide lowland that rolls more gently than the uplands rising out of it here and there. Lone rounded hills stand here and there, and mountains keep a kilometre or two away from where the world starts, so they rise on the skyline. The generator still says where the land is and where the sea is; high land meets the sea in a cliff no more than 25 m tall, and slopes down to the shore as the generator's ground does, only steeper.

| Setting | What it does |
| --- | --- |
| Level count | How many escarpments the land climbs from the lowest level to the highest, each rising as far as the gap between levels |
| Lowest level, Highest level | How high the land lies at its lowest and its highest, in metres, before mountains |
| Area size | How wide an area is, in metres. Each area is one biome through, its borders winding |
| Ramps | How much of the walls' length is a ramp instead of a wall, 0 to 1, so a player can climb up |
| Plains, Rolling, Steps, Canyons, Spires, Peaks, Basins | How often each character of area comes, as weights (see [[Generator Nodes#Levels|Levels]]): open plain, rolling ground, broad steps, ravines with natural bridges over them, spires in groups, a range of mountains 550 to 1200 m tall, or a basin sunk towards the lowest level |
| Oceans | How much of the world lies under open ocean, 0 to 0.97 (0.9 unless set): the land stands in continents some 25 to 40 km across, an hour or so to run across, each a whole land with capes, gulfs and bays, and open ocean tens of kilometres wide between any two, so reaching the next means a boat. The world starts on a continent a few kilometres in from its coast, the ground round the start kept as it was |

A biome's [[Biomes#Land|land]] rolls over the slopes as much as its area's character says, and stands a quarter as tall past its first 45 m, so a biome of mountains rolls in broad hills: the mountains are the areas of peaks'. Walls, their rubble and the mountains' upper slopes are bare rock, showing the biome's [[Biomes#Rock Layers|rock layers]] where it has them. A biome that keeps to a height, such as snow, counts that height from the escarpments' ground, so snow lies on the mountains and not on every high slope. Rivers start only where a good deal of ground drains, so there are fewer of them, and larger: most are 12 to 50 m across and deep enough in the middle that a player swims across. A few great rivers run first, from where four square kilometres drain, broad and deep, and run on across the lowland to the sea; the smaller rivers run into them. With **Land from** set, the area where the world starts sinks to the lowest level.

There is no limit on how high the levels go. Land standing high costs more to make: a column of ground 330 m high has about four times the chunks of one 40 m high and takes about twice as long. Rock layers under high ground take some memory, since a chunk of one block takes almost none. What you build is saved and sent as it always is, however high the land.

### Half steps

With **Slabs** on, the ground's top is laid to the nearest half block, not the nearest whole one. Where the generator's ground lies within a quarter of a block of a block's middle, that block is a slab of the top block there: half as high, lying low, drawn and named as its block is. So a hillside rises in steps half a block high, twice as many as before, and a gentle slope reads as one. A character walks up them without jumping, as it walks up any slab, and still has to jump up a whole block.

Any block the ground's top can be is laid as a slab, with no block of its own needed: the world's Top and Under blocks, each biome's top, under, steep and shore blocks, and every block that covers. The world numbers each one's slab after its other blocks as it loads, marked **slab** in its file. A block that is no cube, or is water, or is seen through, as leaves are, keeps whole blocks.

Water lies on whole blocks: there are no slabs under a river, a lake or the sea, so the water meets its bed. Nor are there any where ground hangs over the top or a cave opens just under it. Trees and other structures stand where the slab would be, on the whole block under it, not half a block up. The far view, whose blocks are larger, keeps whole blocks. A world written before slabs keeps whole blocks until **Slabs** is switched on.

### Tall worlds

Nothing limits how high a generator's ground stands or how far down **Lowest block** goes: mountains and tablelands hundreds of blocks high, with rock hundreds of blocks deep under them for caves in many layers. Set Lowest block as far under the world's corner as the deepest cave you want, and a little more.

Depth costs little. Rock that nothing is hollowed out of is kept as whole chunks of one block, which are not made a block at a time, take almost no memory and are never drawn. A Cave Network, Arches and Raised Land say how high and how low they reach over each column, so only the cells between are asked about. A chunk column of plain ground takes about 3 ms at 256 blocks tall and 4 ms at 1024; one over three layers of caves about 28 ms and 39 ms. Tunnels, Chambers and Noise 3D can hollow rock at any depth, so with those every block down to Lowest block is asked about: keep such a world shallower.

### The floor

A generated world's lowest blocks are its floor: from **Lowest block** up, as many as **Floor depth** says, two by default, of the **Floor block**, or the base block where it names none. Nothing changes them: not the brush, not a script's `Blocks.Set`, `Blocks.Fill` or `Blocks.Break`, not mining or a blast. So nobody digs down into the void or falls past the bottom of the world.

The floor is laid last, over whatever the ground put there. A cave, a basin, a canyon or a sea whose bed reaches down to it stops on it, and nothing the generator builds is built into it. Far off, the far view's coarser blocks have the floor too. Ground that would sink under the floor, as a deep basin or sea floor under a shallow Lowest block does, has the floor block for its bed there, so set Lowest block deeper than the deepest ground you want.

Turn **Floor** off for a world that should open onto nothing underneath, such as islands floating in the sky. A world made before worlds had floors has one, on, at its own Lowest block.

### Deep ground

Deep does not have to mean underground. A generator can cut chasms hundreds of metres down and leave their floors open to the sky, or roof them over at the land's height with holes where light falls through (see the [[Generator Nodes#Chasms|Chasms]] and [[Generator Nodes#Roof|Roof]] nodes, and the **Rifts** preset). A chasm's floor is the generator's ground: it takes the top block, the under block and the base block like any other column, and plants and structures stand on it. A roof's top takes the blocks of ground as high as it stands, so the land over a cavern looks like the land round it.

A biome can keep to ground that is sunk, by its **Sunk** range: how far under the land round about its ground lies, in metres, as the generator's Output's **Sunk** says. A biome with a Sunk of 40 m to 2000 m covers every chasm and cavern floor at least 40 m down, whatever the climate there, so a forest of ferns can grow at the bottom of a rift in desert country. Where no biome keeps to sunk ground, a chasm's floor is the biome of its climate and height, as anywhere else.

### Biomes

A world's ground is one kind of country until it has [[Biomes|biomes]]. A world first given a generator starts with three [[Biomes#Showcase biomes|showcase biomes]] and their trees. List others under **Biomes**, or press **Add Starter Biomes** there for eight ready ones, and each place takes the blocks of the biome its climate and height make it: snow on the heights, sand in the dry heat, moss in the wet. The world's own Top, Under and Base blocks are used wherever a biome names none.

### Covers

Biomes replace covers, and a world that lists biomes shows none. A world without biomes can still have them.

A block can **cover** generated ground in place of its top block, by the ground's climate and height. Under **Build**, pick the block for the brush and tick **Cover**, and its rows show:

| Setting | What it does |
| --- | --- |
| Biome | Sets its temperatures and humidities to a biome's at once (see [[Surfaces#Biomes|Biomes]]) |
| Temperature, Temperatures | Covers only between two temperatures, in °C |
| Humidity, Humidities | Covers only between two humidities, from 0 for dry to 1 for wet |
| Height, Heights | Covers only between two heights in the generator's world, in metres |
| Depth | How many blocks deep it lies |

Snow covering where it is below freezing, sand where it is hot and dry and low, gravel on the tops. Where two blocks would cover the same ground, the one the world came to hold later lies on top. A cover is the world's, not the block's: the same snow can cover one world's peaks and none of another's. A change to the generator makes the ground again, with what you built on it kept.

### Overhangs and caves in the generator

Overhangs and Caves can belong to the generator rather than the world, so every world on that generator shares them. **Move to Generator**, above the settings, moves the world's two numbers into its generator. The generator's graph gains the nodes that make them, and the generator shows three rows of its own:

| Row | What it does |
| --- | --- |
| Overhangs | How far steep ground is pushed in and out, in metres |
| Tunnels | How wide the long winding caves are, from 0 for none to 1 |
| Chambers | How much of the ground the wide low caves take, from 0 for none to 1 |

The world's own Overhangs and Caves rows go, since the generator now makes both, for this world and any other on the generator. The ground of a world whose **Offset** is 0, 0 stays exactly as it was. A world placed elsewhere takes the caves that lie there in the generator's world, so its caves move.

The nodes are wired into the **Volume** of the graph's Output, which is the ground in three dimensions: how far into the ground each place is. A terrain of heights reads the Output's height and never its Volume.

| Node | What it makes |
| --- | --- |
| Solid | A height made solid: the generator's own ground with nothing wired in |
| Overhangs | Ground pushed in and out by **Amount** metres, in bulges **Size** metres across with **Octaves** finer ones over them. It pushes where its **Mask** says, and steep ground alone with no mask wired in |
| Tunnels | Long winding caves, **Amount** wide and winding over **Size** metres, kept **Roof** metres under the ground. Their width grows with Size: the default 72 m makes a few tunnels some 6 m across; 20 m or so, a close web of thin ones |
| Chambers | Wide low caves **Size** metres apart (100 m by default), taking **Amount** of the ground, kept **Roof** metres under it |
| Cave Network | Rooms you make as prefabs, joined by winding tunnels, without end or as one bounded level. [[Caves]] is about them |
| Noise 3D | Noise through space, from **Low** to **High** |
| Combine | Two of these made one: **Union**, **Subtract** or **Smooth**, which runs them together over **Blend** metres |

What a Subtract takes away counts as caves: the far rings are made without it, the sea does not flood it, and the ground's layers run through it. A Volume is read up to 64 m over the generator's ground and no higher.

### Writing the land into the generator

A world with Levels on, or with biomes that have land of their own, lays nodes into its generator's graph each time it makes ground: the Levels node, each biome's land masked to where the biome is, its mountains cut to massifs, its climate counted from the floor, spires and arches, rivers, and its Overhangs and Caves. None of them shows in the Generator panel. **Write Land into Generator**, above the settings, writes them into the generator as ordinary nodes, so you can see the whole of what makes the ground and change any of it.

The nodes are laid out under the graph's own, a part at a time, and each part is framed by a comment saying what it is: **Where the Land Rises**, **Levels**, one **Land** frame for each biome, **Mountains Cut to Massifs** inside a biome's, **Floors and Walls**, **Climate Counted from the Floor**, **Rivers**, **Overhangs and Caves**, **Spires and Arches**, and **Pillars, Bridges and Overhangs**. From then on the world lays nothing in itself, and its own Overhangs and Caves rows go, as they do after Move to Generator. Its ground is exactly what it was.

The written nodes still keep to the world: a Climate Mask of a biome is that biome's regions in this world, and the Levels node's areas are the world's regions (see [[Generator Nodes#Levels|Levels]] and [[Generator Nodes#Climate Mask|Climate Mask]]). Another world on the same generator makes its ground from the written graph too, so write the land of a world whose generator is its own. A generator that holds written land is never laid into again, so undoing the step, which brings back the world's own settings but not the generator's file, leaves the ground as it is; take the written nodes out in the Generator panel, or undo there, to have the world lay its land in once more. A tool does the same as the button with `block_world.write_land`.

## Without end

Generated ground can go on **without end**: tick **Endless** under its generator's settings, and its ground is made round the camera as it goes, from its generator, a column of chunks at a time on threads of their own, the nearest first: what is round the camera and where it is heading, then the rings out from it, a few of their columns always on the way so the horizon keeps up with a camera flying on.

| Setting | What it does |
| --- | --- |
| View distance | How far round the camera its own blocks are made, in metres: built on, stood on and drawn |
| Far distance | How far coarser blocks are drawn beyond, in metres: up to 16 km with metre blocks (see [[Block Worlds#The far view]]) |

### A set size

A world without end can be as large as you like and still end. Tick **Set size**, and its ground is made round the camera as it goes, as without end, but only **World size** blocks along X and Z from its Obj. Nothing is made or kept for ground no one is near, so a world 100 km across costs no more than one of 1 km. Past its edge lies its **Edge**:

| Edge | What lies past it |
| --- | --- |
| Sea | Sea without end. The land sinks into it over **Edge width** metres inside the edge, with a coast and beaches of its own, its sea bed **Sea depth** metres down; the generator's rivers run off into it |
| Cliffs | A wall of cliffs **Cliff height** metres over the sea, rising in sheer faces with ledges between them over **Edge width** metres inside the edge, and high land past it |
| Nothing | No ground at all: the world stops at its edge, its rock showing in its sides |

The edge wanders in and out by up to half its width, so a coast or a wall of cliffs is no ruled line. A sea or cliffs edge is the generator's own ground (see [[Generator Nodes#World Edge|World Edge]]), so the far view, the map, structures and rivers all keep to it, and the biomes' pillars and arches stop at the coast. Players can walk off a Nothing edge: keep them in with your own wall, or with cliffs.

Flat ground can be as large as you like too. Under **Settings**, tick **Streamed**, or give **Ground size** more than 4096 blocks a side: the world gets a generator of its own beside its file, `<world> Flat.worldgen`, that makes the same flat ground at its height, and it is streamed to its size with nothing past its edge, its own blocks made out to 256 m and the far view drawn out to 16 km, so much of it is seen at once. Its Top, Under and Base blocks stay its own. Build on it anywhere: what you build is kept as the world's changes, written beside it as you save, and comes back as you come near again. Edit its generator to give the flat ground hills later.

Ground that is not streamed, flat or generated with **Endless** off, is made whole when it loads and reaches 4096 blocks a side at most.

Beyond its view distance, it is drawn in rings of coarser blocks, each ring's blocks twice as large as the one inside it, so mountains stand on the horizon at a fraction of the cost. A coarse ring shows the ground until the finer one inside it is drawn, and never where it is. Only its own blocks near the camera can be built on and stood on.

Where the rings begin, their blocks are at their largest on screen: with metre blocks and 256 m of its own, about seven pixels of a screen 1080 tall. **Far block size** in the quality settings keeps them smaller: the first ring is pushed out until its blocks show no larger than it says where it begins, each ring after it twice as far, and the world's own blocks are drawn on past the View distance out to the first ring, made from the generator as the rings are, for drawing alone: nothing stands, grows or is built on them there, and what you built shows as it does in a ring. How large blocks show goes by how high the game's camera sees, not by the window, so a window resized makes nothing again. Ultra keeps them to three pixels, High to four and Medium to six; Low draws the rings where the distances put them. It costs more blocks drawn and more made: on High, with metre blocks and a camera seeing 70° high, its own blocks are drawn out to 384 m where they stopped at 192 m.

### The far view

From the third ring out, the world is the **far view**: up to five more rings, the last with blocks 128 times as large as the world's own, so with metre blocks and a View distance of 128 m the ground reaches 16 km. The far view is made from the generator's heights, climate and sea, as columns of blocks one over another, which is quick to make and small to keep. It shows the ground's surface, its layers and its sea, and the overhangs and caves the generator makes where they reach the surface: a crag leaning out over a valley, a cave's mouth in a cliff, a sinkhole. One narrower than a block of its ring leaves the ground whole there, and caves deep under the ground are left out, unseen from so far off.

Everything a streamed world makes, endless or of a set size, is kept in the project's `.voxear/FarView` folder once made: its own blocks round the camera, and every ring of the far view with the trees and structures on it. Ground seen once comes back at once, from a world's first ring out to its horizon, and is made again only where the world's ground, its generator, its biomes or structures, its layers or the paint over it changed; changing how it looks or how far it is drawn keeps it. The folders of the two ground settings last used are kept beside it, so a setting tried and set back finds its far view again, and older ones are removed. What you build shows in every ring once the camera has gone from it, wherever it fills at least an eighth of a ring's block: a castle stays on the horizon, and a fence post does not grow into a tower. Ground taken out shows the same way, wherever at least half of a ring's block was dug: a quarry or a crater stays in the hillside, and a cellar does not hollow the hill.

#### Baking the far view

A streamed world makes its far view as the camera first comes near, and a world with many biomes and structures can take minutes to reach its horizon. **Bake Far View** from the command palette makes it all beforehand: every tile of the far view's rings over the whole world, or for a world without end 16 km round where the Scene view looks from, with its trees and structures, on every core but two. The status bar shows the level under way and the tiles done; **Stop Far View Bake** stops it, and baking again goes on from where it stopped. The coarsest rings are baked first, so the horizon is ready soonest. Select the Block World first where a level has more than one.

Once a ring is baked, the world reads its columns before any others, the coarsest first, so the horizon is there within a second or two of the world loading, and the finer rings and the world's own blocks fill in under it. What you build shows in a baked ring as it does in any. A bake is kept with the far view in `.voxear/FarView`, and is made again only where what it was made from changes, as the rest of the far view is.

The palette's bake starts at ring 3, the first of the far view. `from=1` bakes rings 1 and 2 as well, as their blocks with their trees and structures, so the ground just past the world's own blocks is read too. They take far more room: about 175 MB for rings 3 and 4 of a 51 km world, and about 2.7 GB for rings 1 and 2.

**A game's build takes the bake with it.** Each world's last bake is copied into the build, only the rings baked whole, so players see the horizon at once the first time they play. A built game keeps what it makes of the far view beside its saves, and reads the bake where it has made nothing of its own. Bake again before building after changing a world's ground: a bake made from other ground is not read.

```
vox editor call blocks.bake_far from=3
vox editor call blocks.bake_far_status
vox editor call blocks.bake_far_stop
```

A minimap and a map of the world are made from the same ground as the far view, with what was built and dug: see [[Maps and Minimaps]].

Its own blocks are made a column of chunks further out than they are drawn, and each column's faces are made on those threads too, once the columns round it have their blocks. So every column is made once, its edges meeting the ground beside it, and the game never waits for one.

A [[Block Worlds#Water|sea]] runs on across the rings unbroken: it stands as high in every ring, and its water shows no sides where they meet, nor at the edge of what is made, where the world goes on.

The rings fade into each other rather than ending at a line. Round where the world is looked at from, each ring is drawn whole out to its last column, and over that column it thins away while the coarser ring under it fills in, pixel by pixel; with TAA on the two blend, and without it the ring changes halfway across. Where the finer blocks of a stretch of ground are made after the coarse ones show, the coarse ground stays until the finer is all there, then the two cross over in a little over half a second, so nothing pops in. A [[Voxel Terrain]], drawn smooth, fades its rings into each other the same way. A view through a [[Portals|Portal]] changes ring as it always did.

Far off, a world looks as it does near:
- **Trees** past where the sun's shadows reach take as much of the sun as a tree's leaves near take between them, most of them shaded by the others, so far crowns are not flat, sunlit boxes beside the shaded ones near.
- **Ground** past where a Foliage's plants, or the ground cover its blocks grow, are drawn takes their colour, as much as they would hide of it seen from the camera: less from above, most of it at a low angle, so a meadow of red flowers stays reddish and grass stays as green as its tufts made it. Where the small cubes of its faces still show, the plants stand among them first, a small cube each, and further on, or in a world without small cubes, in cells about as small, so the meadow keeps its grain where the tufts end, and further still in patches about a tuft wide, some lighter and some darker. Their colour is their box model's, and only the tops of the blocks they grow on take it. A plant of any other model colours nothing.

- **Haze** builds up over the distance under either sky, and closes in where the far view ends, so the last rings fade into the sky (see [[The Sky#Haze]]).
- **Lights** show as small points once they are too far off to light anything, a lamp's and a glowing block's alike, so a village with torches or lit windows reads at night from kilometres away (see [[Lights#Lights far off]]).

A new world has all of this from the start, set to meet: its own blocks out to 256 m, the far view to 16 km, the haze closing in there, and lights shown as points out to 20 km, past the far view's edge. The Infinite World's villages hang lanterns in their windows and over their wells, so they show at night from far off. Nothing needs setting up; each part has its own settings where it is described.

What you build is kept as it goes out of reach and made again as it comes back, and saving keeps it all, near or away, in its `.blocks` file. In a game it is made round the camera; in the editor, round where the Scene view looks from.

With the [[Floating Origin]] switched on, positions stay exact however far the camera goes: the world's middle moves along with it, and the chunks already made stay as they were.

### Quality and detail

How much making worlds without end may spend, and how far they are drawn, is set in **Project Settings ▸ Quality ▸ Block Worlds**, and a game's options can change it while the game runs. **Quality** picks a preset; changing a number under it makes it **Custom**. A slow machine draws less; a fast one can draw a world further than it says, for a better view.

| Setting | What it does |
| --- | --- |
| Quality | Low, Medium, High or Ultra; Custom once a number is changed |
| This machine | Keeps these settings for this machine only, beside the game's saves, and leaves the project's as they are |
| Threads | How many threads make terrain at once, heightmap tiles too |
| Columns at once | How many columns of chunks are made at once, the nearest first |
| Upload a frame | How many megabytes of chunks go to the GPU a frame: a world with more to show comes over several frames, shown as it was until then |
| View distance | The furthest a world's own blocks reach, in metres, whatever its near detail |
| Far distance | The furthest its coarser blocks reach, in metres, whatever its far detail |
| Near detail | How many times as far as the world's own View distance its blocks reach |
| Far detail | How many times as far as the world's own Far distance its coarser blocks reach |
| Plant detail | How many times as far as each Foliage's Draw distance its plants are drawn, the woods they show as far off starting that much further out. Under 0.75 a world's trees and towns of blocks are built into one coarser ring fewer, under 0.5 two fewer |
| Far block size | The largest a coarser ring's blocks show where the ring begins, in pixels of a screen 1080 tall. The first ring is pushed out, the world's own blocks drawn on past where they are made, until they are no larger, each ring after it twice as far. 0 draws the rings where the distances put them |

| | Low | Medium | High | Ultra |
| --- | --- | --- | --- | --- |
| Threads | a quarter of the cores | half | all but two | all but one |
| Columns at once | as many as the threads | twice the threads | three times | three times |
| Upload a frame | 4 MB | 8 MB | 16 MB | 32 MB |
| View distance | 64 m | 128 m | 192 m | 512 m |
| Far distance | 1 km | 4 km | 8 km | 32 km |
| Near detail | ×0.5 | ×0.75 | ×1 | ×1.5 |
| Far detail | ×0.5 | ×0.75 | ×1 | ×2 |
| Plant detail | ×0.5 | ×0.75 | ×1 | ×1.5 |
| Far block size | 0 | 6 px | 4 px | 3 px |

A project starts on High, which draws a world as far as it says, up to 192 m of its own blocks and 8 km of rings. A world of 256 m and 16 km is drawn to 192 m and 8 km on High, to 384 m and 32 km on Ultra, and to 64 m and 1 km on Low. However far it is drawn, every ring is as many columns across as the world's own blocks, each twice as large as the one inside it, so a world drawn further has wider rings, or a ring more round them, never a gap or a seam. A machine never uses more threads than one fewer than its cores, whatever the setting says, and a preset never fewer than two. So a machine of 24 cores makes terrain on 6 threads on Low, 12 on Medium, 22 on High and 23 on Ultra, and one of 4 cores on 2, 2, 2 and 3: how far a preset draws is the same on both, and the faster machine makes it sooner. Terrain's threads run a little behind the game's own, so making terrain on most of the cores does not hold a frame back.

What each preset costs on an RTX 3070 at 1280×720, looking over the GrownPlants sample's endless world (256 m and 16 km) from 220 m up, once every chunk round the camera is made: the GPU frame is the least of 60, and memory is the GPU's buffers for blocks and the engine's heap, most of it the world's blocks.

| | Low | Medium | High | Ultra |
| --- | --- | --- | --- | --- |
| Drawn to | 64 m, 1 km | 128 m, 4 km | 192 m, 8 km | 384 m, 32 km |
| GPU frame | 3.3 ms | 3.5 ms | 4.1 ms | 6.1 ms |
| Blocks' triangles | 0.12 million | 0.38 million | 0.93 million | 3.2 million |
| Blocks on the GPU | 25 MB | 41 MB | 73 MB | 137 MB |
| Heap | 0.18 GB | 0.32 GB | 0.49 GB | 1.4 GB |

Ultra makes about four times as many chunks as High, so a world takes about three times as long to fill in round the camera when it starts or the camera jumps.

A change takes hold at once, even while a world is being made round the camera, and nothing already made is made again. From a script, a game's options menu sets it, and keeps the player's choice for their machine:

```csharp
World.Quality = WorldQuality.Ultra;
World.SaveQuality();
```

`World.Threads`, `World.ColumnsAtOnce`, `World.UploadMegabytes`, `World.ViewDistance`, `World.FarDistance`, `World.NearDetail`, `World.FarDetail`, `World.PlantDetail` and `World.FarBlockPixels` read and set the numbers, and setting one makes `World.Quality` Custom:

```csharp
World.NearDetail = 1.25f;
World.PlantDetail = 2f;
World.SaveQuality();
```

What a script sets is not written to the project. `World.SaveQuality()` keeps it for this machine, in `Graphics.toml` beside the game's saves, and the game starts with it from then on, in the editor too; `World.ResetQuality()` forgets it and goes back to the project's at once, and `World.QualitySaved` says whether this machine keeps its own. A tool reaches the same settings with `vox editor call world_quality.get` and `world_quality.set`, as the MCP server does:

```
vox editor call world_quality.set quality=ultra plant_detail=2
vox editor call world_quality.set machine=true quality=low
```

## The blocks a world holds

A world can hold any [[Blocks|block]] of the project, with nothing to set up. Pick one for the brush, for the ground or for the sea, and build.

The first time a world holds a block, it gives the block a number, and it keeps that numbering in its `.blockworld` file. You never see it and never edit it. A number is given once and never changes, so nothing you built changes as the project gains blocks or loses them.

A world draws its faces 256 ways at most: a way for each colour or material a face is drawn with, so a plain block takes one and a block with a top and a bottom of its own takes three. A world with no room left says so once in the Console, and the block is not placed.

A block deleted from the project while a world holds it is drawn bright pink in that world, so it is easy to find. The [[Blocks#The Blocks panel|Blocks panel]] says which worlds hold a block before it deletes one.

### Worlds made before blocks were assets

An older world kept its kinds of block in its own file. When such a world opens in the editor, each kind you made by hand becomes a block, named after the kind, in a **Blocks** folder beside the world, and the Console says how many. The world then holds those blocks by the numbers its kinds had, and its file is written at once. Nothing built changes, and it is drawn as it was.

A game loads an older world as it is, without the editor, and draws it the same.

## Water

A block whose **Liquid** is **Water** is water, drawn see-through with the same look as the sea and Pools. Its **Color** is the water's own colour, the colour it shows where it is deep: lake green, sea blue or a muddy brown. Water has no materials, so its Material, Top and Bottom rows go. Build with it as with any block.

Water shows its faces only where it meets air: a pond in a hollow is its top alone. The ground under it and round it shows through it, bent as light bends going into water, and dimmed by as much water as the view goes through: a shallow edge is clear, a deep middle shows its colour. Its top ripples, catching the sky and the sun, with a line of foam where it meets the shore. From under the water, its top shows the world above it.

Nothing stands on water. Physics leaves it out, so things fall through it to the ground under it, and a Rigidbody with **Buoyancy** floats in it as it does on a Pool: the top of the water in its column is the surface.

### Flowing water

Water flows. Each block of water you place is a **source**: it stays full and never runs dry. Water runs out of it, down first and then out over the ground or over still water, an eighth of a block lower for each block it goes, for seven blocks at most. Over an edge it falls as a column to the ground below and runs on from there. Falling water runs out only once it lands on ground, so a waterfall keeps to its column, and water falling into a lake joins it. A block with a source on each of two sides becomes a source itself, so a gap between two pools fills to the brim. Take a source away and the water it fed dries up behind it. Dig into the bank of a pond or the sea and the water runs into the hole.

Falling water shows that it falls. White threads run down its sides: few at its top, where it is still a sheet, and most of it lower down, where it has broken up. Where it lands, mist hangs over its foot and spray is thrown up from it, more the taller the fall, and where it lands in water, foam is churned up beside it, in a pool a block deep or in shallow water running out from it alike. The mist and spray show for the eight falls nearest the camera, within about a hundred metres.

Falls are heard too: a roar from where each lands, louder the taller and wider the fall, for the four nearest the listener within about fifty metres. The sound is the engine's own, made as the game starts, and as loud as the Storms component's **Sounds** says, as the weather's are (see [[Storms]]). The Audio panel lists each as **Waterfall**.

Water flows five blocks a second, the same on every machine, both in play and in the editor as you build; while a game is paused, it stands still. It starts wherever something changes, so a generated sea stays as it was made until you dig into it or build beside it. It stays within the chunks its world reaches: at the world's edge it stops as if at a wall. Saving keeps the water where it has run to.

For a sea, pick a block of water as the **Sea block** of generated ground: the air below the generator's sea level is filled with it.

### Rivers and currents

A generator with a [[Generator Nodes#Rivers|Rivers]] node, as every land preset has, fills its rivers and lakes with the Sea block too, each column as high as its water stands. A world whose generator has none, as one written before presets had rivers, gets them with its **Rivers** setting on. Where a river drops over a cliff, its waterfall is a curtain of falling water over a pool at its foot. A river rises from a spring's pool, high on a hill where it can, and reaches the sea through a mouth that widens to meet it, or ends in a lake or a pond (see [[Generator Nodes#Rivers|Rivers]]).

A river's blocks are sources, so it never runs dry, and each keeps which way its river flows and how high its water stands in it, so its surface comes down in eighths of a block as water placed and running out does, not a block at a time. Its ripples drift the way it flows. Water flows of itself too: water running out sideways flows away from what feeds it, and falling water falls.

Flowing water pushes:

| What | How it goes |
| --- | --- |
| A Rigidbody with **Buoyancy** | Floats and drifts with the current |
| A Rigidbody without | Is dragged along the bed as hard as it lags the water: a crate rolls downstream, a boulder hardly stirs |
| A Character Controller | Is carried along as much as it is in the water, fully once in up to its middle, as its **Water push** says. Under a waterfall it is pushed down |

Scripts read the flow at a point with `Water.FlowAt`.

In a [[Voxel Terrain]], water is smooth too: its surface runs between its blocks as the ground's does. A full block's surface is its top, and flowing water stands as high as it flows. A generated sea lies flat at its generator's sea level; it lies over the ground wherever the ground is under it, however shallow, and its surface runs on a block into the shore, so the waterline is where the ground rises through it, with no gaps. It flows as it does among cubes.

With the camera in the water, the view is the same as under a Pool: the water's own colour thickening with distance, light fading with depth, the surface from below, a waterline across the lens as you come up. The water round the camera is found from the top of its column, as far as that top runs along X and Z, so the ground beside a pond stays dry to look at. The waterline lies level, as the water's top is flat, and the ground under the water is lit as it is from far off, whether the camera is near the water or not.

Not done yet: the ground under the water has no dappled light, as a Pool's bed has; a fall makes no sound; and in a [[Voxel Terrain]] falling water has neither its threads nor its splash.

### Rough seas

The sea is flat in calm weather. Under a [[Storms|storm]], and under windy weather over the whole level, it rises and falls in a swell: long waves that run with the wind, higher the harder the storm blows, calm again beyond its edge. A crest stands at the sea's own height and a trough as far under it as **Swell Height**, three metres in the hardest storm unless you change it. Crests break into white water.

Only the sea is rough: water that stands at the generator's sea level. Ponds, rivers and anything you build with water blocks stay calm. In a world with no generated ground, all still water is its sea.

No block changes. The swell is in how the water is drawn and in what [[Floating Objects|floats]] on it, so nothing of it is saved or sent, and it is the same on every machine: it is worked out from the storms and their clock. A Rigidbody with **Buoyancy** rides it, `Water.HeightAt` gives its height and `Water.FlowAt` its water's movement, up and down and along with the waves.

The level's **Storms** component (see [[Storms#Storms that come by themselves|Storms]]) says how the sea is drawn:

| Setting | What it does |
| --- | --- |
| Sea Look | **Small Cubes**, the usual: quarter-block cubes that rise and fall. **Block Steps**: columns a block wide that stand half a block higher or lower. **Smooth**: a rolling surface. **Flat**: no swell, whatever the weather |
| Swell Height | How far the deepest trough of the roughest sea lies under a crest, in metres |
| Storm Whirlpools | Whether strong storms raise whirlpools over deep water |
| Maelstroms | Whether great whirlpools stand at places of their own in a generated sea |
| Night Glow | How much warm seas glow blue at night, where the water breaks and in specks that come and go. 0 for none |

From scripts these are `Sea.Look`, `Sea.SwellHeight`, `Sea.StormWhirlpools`, `Sea.Maelstroms` and `Sea.Glow`.

### Shallows and shores

The swell calms as the sea grows shallow, and never draws the water down to its floor. Where a rough sea is a few metres deep or less, it breaks: lines of white water run in to the shore at the swell's pace, bent along the coast, the water drawn down before each as it rises and foam left behind it, and the shore's edge washes white as each comes in. A steep shore has them close together, a gentle beach far apart. What floats rides the calmer swell of the shallows as it is drawn.

The depth is read from the blocks every few metres over the 250 metres round the camera; further out the sea is taken to be deep.

### Frozen seas

Where the air over the sea is two degrees below freezing or colder (see [[Temperature]]), the sea freezes over, in a few minutes, and thaws again in a few once the air is above freezing. A sea that is that cold when the level loads is frozen from the start, out to the far view. Where it is part frozen it lies in floes, a block or a few across, more of them the colder it has been; frozen hard, it is ice all over, white where snow lies on it.

Frozen sea holds still in any storm, and it bears weight: players, characters and anything that falls on it stand on it, and slide, for it grips as little as ice does. It is still water under the ice, and no block changes. `Storms.At(position).Ground.Frozen` tells how much of the sea there is frozen.

### Whirlpools

A whirlpool draws the sea down into a funnel of steps with white arms that turn. Its water runs round its middle and in, fastest a little way out from it, and down at the middle itself, so what floats is carried round, drawn in and pulled under.

| Whirlpool | Where |
| --- | --- |
| A storm's | Under a storm blowing at more than seven tenths of its strength, where the sea is ten metres deep or more. It drifts with its storm and goes as the storm weakens |
| A maelstrom | At seeded places in a generated sea, where the water is fourteen metres deep or more all round: 22 to 38 m across, drawn 7 to 12 m down. The same for every player |
| Your own | `Sea.AddWhirlpool(position, radius, depth)`, which gives a `Whirlpool` to `Remove()` later |

```csharp
namespace Game;

public sealed class Swallower : Behaviour
{
	protected override void OnEnable()
	{
		Sea.Swallowed += Sink;
	}

	protected override void OnDisable()
	{
		Sea.Swallowed -= Sink;
	}

	protected override void Update()
	{
		// A swimmer in the middle of one goes under.
		if (Sea.WhirlpoolAt(Transform.Position) > 0.9f)
		{
			Log.Info("Dragged under");
		}
	}

	private void Sink(Obj boat)
	{
		boat.Destroy();
	}
}
```

`Sea.Swallowed` is raised once for each floating Rigidbody as it reaches a whirlpool's middle. `Sea.WhirlpoolAt` is how far into one a point is, from 0 at its rim to 1 at its middle, for what moves without a Rigidbody.

Not done yet: from under the water its top looks flat in any weather; the swell does not calm in the shallows or break on a shore; and the sea does not freeze where the climate is cold.

## Building

With **Build** showing, the brush works in the Scene view over the selected world's blocks, its outline round the blocks it would change.

| Setting | What it does |
| --- | --- |
| Brush | **Place** puts the picked block against the face under the pointer; **Break** takes the block there away; **Paint** turns it into the picked block, keeping its shape: a slab becomes the picked block's slab, lying or standing as it did, and a stair becomes the picked block where that is a stair too (a stair, fence or pane painted with a plain block is left as it is); **Model** builds a model of blocks (see below); **Use** uses the block clicked, as a player would; **Link** links a lever or a button to the blocks it drives; **Restore** puts the blocks under it back as the ground was generated, its [[World Layers|world layers]] with it, so what was placed or broken by hand there goes; **Land**, **Height**, **Biome** and **Erase** paint the generator's own land, mountains and biomes (see [[Painting Land]]) |
| Size | How many blocks across it reaches: 1 for a block at a time, more for a ball of them |
| Block | The block it builds with, picked from all the project's blocks. The ones you built with last come first |
| Model | With the Model brush, the `.vox` model it builds |

A block double-clicked in the [[Blocks#The Blocks panel|Blocks panel]], or dragged from it onto **Block**, is picked too.

A [[Blocks#Blocks of parts|block of parts]] is put down standing as a player would put it: a stair rising away from the view, a slab lying on the face clicked, a door on the far side of its block with its hinge on the side it was put nearer. Its outline shows its boxes as they will stand. Press **R** to turn it on a quarter, or, for a slab, a lever or a button, on to its next side. A door put down takes its upper block over it, and breaking either block of it takes both.

With **Restore**, a stroke takes back what was built and dug by hand under the brush, **Size** blocks across, as one step to undo: the world's ground as its generator made it, with any Ground Fits, Roads and Area Fills over it. It works where the world has made its chunks; `vox editor call blocks.restore from=… to=…` does a box at once.

With **Use**, a click uses a block as a player would: a door opens, a lever turns over and drives what it is linked to. With **Link**, click a lever or a button, then each block it should drive: a line shows each link. Click a block linked already to take its link away.

Click to build once; drag to go on, the brush working again as the pointer moves on by half its size. A brush that builds reaches through water to the ground under it, and what it places takes the water's place; with water itself picked, or breaking, it meets the water. Hold **Shift** to break while placing, and to place while breaking. Each stroke is one step to undo, the number a world gave a new block with it. The brushes work while playing too, on the world selected: what you build there goes when play stops, as everything played does.

## Models of small blocks

A **Block Model** is a `.vox` file, as voxel sculpting tools save them: a model of coloured blocks, or a scene of several placed together. Put one in the project like any other asset. With the brush on **Model**, its **Model** row picks one, its outline shows where it would stand, and a click builds it standing on the face under the pointer, its middle over the block clicked. Up in the file is up in the world, and each model of a scene stands where the scene puts it.

Each of its colours builds with a colour of the world's own: one the world has already, or a new one. A model's colours are kept in the world's file with its numbering, out of sight, and are no blocks of the project, so a model of two hundred colours is not two hundred files. Once the world has no room for more ways to draw a face, a colour builds with the nearest one there is. A click builds the model once, and is one step to undo, the colours it added with it.

For a world of small coloured blocks to sculpt with, make **Block size** small before you build: at 0.1 m, a model 32 blocks high stands about three metres tall.

## Plants a world grows

A Block World can grow its own grass, flowers, bushes, rocks and trees, and what lies about among them: sticks, fallen logs, stumps and pebbles. Under **Settings**, the **Add plant** row takes a model: pick one there, or drag one onto the row from the Project. It becomes a [[Foliage]] under the world's Obj that grows by itself on the world's top block, a plant here and there. Select that Foliage to change where and how thickly it grows (see [[Foliage#Growing on a Block World]]).

The row also offers the **starter plants**, each made of small cubes to sit well among blocks, eight of them for the sea's bed. Picking one writes its model into the project's `Plants` folder as a [[Box Models|box model]] and grows it as suits it. **All Starter Plants**, at the top of the list, adds every one the world does not grow yet, in one step:

| Plant | Where it grows |
| --- | --- |
| Grass Tuft | On more than half the world's top blocks |
| Tall Grass | In patches about 9 m across, where it is not dry |
| Flower, Daisy, Bluebell | In patches: red flowers anywhere, daisies where it is mild, bluebells where it is cool and wet |
| Fern | In patches where it is wet |
| Mushroom | Near trees, where it is cool and wet |
| Bush | Here and there, about 7 m apart |
| Dry Bush | Where it is hot and dry, on any ground |
| Tree | Where it is wet enough, on gentle ground, drawn out to 400 m, and beyond as a wood of blocks. Its trunk collides |
| Birch | Where it is mild, drawn and shown far off as the Tree is. Its trunk collides |
| Pine | Where it is cool, drawn out to 400 m, and beyond as a wood of blocks. Its trunk collides |
| Dead Tree | Rarely, anywhere. Its trunk collides |
| Stump, Log | Near trees. Both are solid: a stump is stepped onto and a log climbed over |
| Stick | Near trees, lying any way round |
| Pebbles | Near rocks and boulders, and as **Shore Pebbles** in patches along the sea |
| Rock | On any ground, steep slopes too, in many sizes. It is solid: walked round and climbed on |
| Boulder | Rarely, on any ground, three metres across and more. It is solid |
| Seagrass | Under water one to twelve metres deep, in patches about 18 m across, wherever the sea is above freezing |
| Kelp | In cool seas, 18 °C and under, in water nine metres deep or more: stalks eight metres tall in forests about 40 m across |
| Branch Coral, Brain Coral, Table Coral, Fan Coral | In warm seas, 20 °C and over, two to fourteen metres down, all four in the same reefs about 30 m across |
| Tube Sponge | Three to thirty metres down, where the sea is 8 °C or warmer |
| Clam | Two to twenty metres down, here and there |

The grasses, flowers, ferns, bushes and trees bend in the [[Wind]] and away from whoever walks through them; stones, stumps, logs and sticks do neither. Seagrass, kelp and the fan coral sway with the water, more under a storm; the other corals, the sponge and the clam stand still.

A starter plant that keeps to the world's top block also grows on the tops of the [[Biomes#Starter biomes|starter biomes]] that things grow on, where the project has them: Grass and Needles Floor, and Moss, Jungle Floor, Dry Grass, Spring Grass and Fallen Leaves where a project made them before the starters' grass was tinted. So add the starter biomes first. Sand, snow and rock stay bare but for stones, dry bushes and dead trees.

What grows near something keeps to it by its Foliage's **Near plant** and **Within** (see [[Foliage#Near other plants and blocks]]): the sticks, logs, stumps and mushrooms near the Tree, the Pine and the Birch, and near the leaves of the starter trees of blocks; the pebbles near the Rock and the Boulder. Take the trees away and those have nothing to grow near.

A starter plant is a model like any other. Open it in the Model window to reshape or recolour it, and every one of them in the world changes with it. To grow a plant of your own, sculpt a box model from cubes (see [[Box Models#Plants and trees]]) and pick it on **Add plant**.

A world without end grows its plants as its ground is made round the camera, the same plants every time. Trees reach past the world's own blocks, onto the coarser ground beyond, as far as they are drawn, and from there the far view shows them as woods of their **Far block**: for a starter tree, a block of its leaves' colour made beside its model. A map draws a plant in that block too, each where it grows (see [[Maps and Minimaps]]). A plant goes when the block under it is dug or built over.

Plants grow under leaves: a tree of blocks has grass and flowers on the ground beneath its crown, and none on top of it.

### Trees of blocks

**Starter Trees of Blocks**, on the same row, gives a generated world trees built of its own blocks: an oak, a birch and a pine, each grown afresh at every place so no two are alike, with [[Blocks#Bushy leaves|bushy leaves]] that sway and, on some oaks and birches, [[Blocks#Vines|vines]]. They are [[Structures#Trees of blocks|structures]] the world's generator builds, so they are dug, stood on and built on as the ground is. Their logs and leaves are blocks made in the Blocks folder beside the world, each drawn with a small picture made with it, in a `Pictures` folder there: bark for a log with rings at its ends, cut-out leaves, and a sapling. Paint over a picture, or give a block a material of your own, and every tree of that kind changes with it.

Their logs are [[Blocks#Logs|logs]]: each trunk is whole logs at its foot, thinning to posts towards its top, and its branches are thin logs reaching out to its leaves. Each tree also has a [[Blocks#Saplings|sapling]], and an item in the project's **Items** folder for its log and one for its sapling: a felled log drops its item, and a sapling item put down or dropped takes root.

Trees of blocks stand on the world's own blocks, out to its **View distance**, and go on into the far view: out to the third ring past it each is the same tree in the ring's larger blocks, standing on that ring's own ground, so none hangs over a ridge or a saddle the coarser blocks round off, and beyond that each kind is a wood of its own leaves, keeping to its structure's biomes, so a grove of blossom is pink far off and a wood of pines dark. Far off as near, they keep off the beach and away from rivers and lakes, unless their structure grows by the water, and stand on no lone spire's top; no plant grown far off stands in a river or a lake. The starter Tree, Birch and Pine are models, drawn far and shown as woods of their far block beyond: use either, or both.

The starter trees stand on trunks long enough for a camera a few metres behind and over a player under them to see past their leaves: an oak's and a birch's lowest leaves are four blocks up or more, a pine's skirt two.

## Trees that come down

A log whose block **Fells**, cut through, brings down the tree it held up: the logs of its block joined to it at its height and over it, the leaves round them, and the vines hanging from them. It comes down only where nothing else holds it, none of its logs going lower than the cut or standing on ground of its own, and where it holds leaves: so a tree falls, and a wall or a house of logs does not. Leaves nearer another tree's trunk stay with that tree.

What comes down is taken out of the world and topples as one piece, away from the side it was cut from: slowly at first, faster as it goes, about the cut, until one of its blocks meets the ground. It is drawn as it stood, its bark, its thin branches and its swaying leaves turning with it, and casts its shadow as it falls. It passes through characters and is no ground while it falls.

A moment after it lands it breaks. Each block drops what its block's **Drops** say, where it lies: by default a log drops its own item, a thin log a share of that as thin as it is, and leaves nothing. The drops are thrown up a little and lie on the ground as small blocks of what they place, turning slowly, those of one item that come to rest together in one stack. An **Item Pickup** on a player takes them up as it walks over them (see [[Blocks and Items from Scripts#Items on the ground|Items on the ground]]), and they go after five minutes lying. If its plant has saplings, the tree scatters some of them where its crown landed, each taking root where it can.

A felled tree's blocks are block changes like any other, saved with the world and sent to a player who joins. So is what lies loose on a world: a tree still falling, at the angle it has turned to and as fast as it turns, and the items lying on its ground, each where it lies, how many and how long it has lain. A save of the scene keeps them, and `Blocks.CaptureEdits` gives them with the world's changes, so a player who joins sees a tree that is coming down go on falling and breaking where it lands, as everyone else does. An item is kept with the world it lies on, or with the first world of its dimension where it lies on none. Putting the changes back takes away what lies loose on each world now and puts what they say in its place.

### Leaves that wither

Leaves hang on logs. A leaf is held while a log is within five blocks of it, counted leaf to leaf, face, edge or corner. When a log is taken out by a player, a script or a tree coming down, the leaves round it are looked at again. Those that no log holds any longer wither one by one, each between one and a half and nine seconds later, and drop what their block's **Drops** say. Now and then one drops a sapling of its tree onto the ground under it. So a trunk dug out from under its crown, or a branch cut off a tree, does not leave leaves hanging in the air.

Only leaves near a log that was taken out are looked at, so leaves put down away from any tree, as a hedge or a roof, stay. A leaf block whose **Withers** is off never withers. Leaves wither only while the game plays.

## Saplings

A [[Blocks#Saplings|sapling]] takes root where there is ground under it, room over it and light enough for its plant. It is planted:

- by a player putting one down, from an item that places it;
- by a tree that comes down, scattering its plant's saplings where its crown lands;
- by a sapling item lying a few seconds on the ground where one can take root;
- by a grown tree itself, letting one fall now and then round its crown, as often as its plant's **Seeds** says, so a wood spreads into the open ground round it and a felled one grows back;
- by the editor's Build tool, or a script: a sapling block put down any way is found and grows.

Each grows on through its plant's **Stages** over its **Grow time**, a stage at a time: its block, or the stage before, gives way to the next, which is the same tree at a larger share of its size, grown from the seed its place gives, so it grows into the tree it was always going to be. Where the next stage has no room, or the light over it is less than its plant's **Light**, it waits; one that waits as long as a stage takes dies and is gone, and a young tree past its first stage stops where it stands. Grown whole, it is a tree like any other, and comes down as one.

A world keeps its growing saplings in a short list, a few bytes each, saved with its changes. Saplings grow only while the game plays, and only in worlds that are loaded. Trees seed only near a player too: each second a few of a world's chunks are looked at, and one holding a tree's leaves lets a sapling fall as often as its plant says for each tree in a world that size. A world stops seeding while 48 saplings grow in it, so a wood never runs away with the ground.

### Room for models

A world's lighting, the shape of its chunks that the GI's and sound's rays see, is kept in the same room on the GPU as every model's mesh: about eight million vertices. A world takes no more than its **Lighting share** of that room, 75% unless **Project Settings ▸ Quality ▸ Block Worlds ▸ Lighting share** says otherwise, and the rest is kept free, so a ship, an animal or a sea creature spawned long after the world has streamed in always has room. As models take that free room, the world gives back the lighting of its farthest chunks, the farthest first, and makes it again when there is room and the camera comes near. A chunk without lighting is still drawn and still collides: only the bounced light and the echoes off it are missing, far from the camera where they are hardest to see. A heightmap [[Terrains|Terrain]]'s tiles take the same share for their shape the rays see, beside the worlds' chunks, and give it back the same way, the farthest tile first.

A world of cubes gives the rays a coarser shape far from the camera: from three chunks off its blocks are seen two together, and from six chunks off four together, its steps smoothed to fit. Bounced light far off reads no different, and the world's lighting takes a sixth of the room it did, so an endless world's lighting reaches every chunk it streams.

Spawning more at once than the free room holds still works: the farthest chunks give theirs back on the spot, and that frame waits a moment for the GPU. Keep the share lower for a game that spawns many large models together, higher for a world with few models and a long view.

The Profiler's counts show the split: **Model vertices**, **Block light vertices** with their chunks, **Free vertices**, and **Block light reach**, how far off the farthest chunk with lighting is. A tool reads it all with `vox editor call mesh_pool.get`.

## How blocks are drawn

The blocks are kept in chunks of 32 a side, only the chunks with blocks in them, so a world is as large as its blocks and no larger. A face is drawn only where a block meets air or water, and faces side by side drawn the same way are drawn as one, so a field of grass is a handful of quads. Each corner of a face is a little darker as the blocks round it close it in, which gives edges and hollows their depth, and takes the light kept for the blocks touching it: sky light and the light of blocks that give it (see [[Block Light]]).

The sheets of [[Blocks#Bushy leaves|bushy leaves]] and of [[Blocks#Vines|vines]] are kept beside a chunk's faces, two words each as a face is, and drawn from either side while the chunk is within 160 blocks of the camera.

The camera draws only the chunks in view, and of each only the faces turned towards it. Caves and rooms closed off from it are passed over too: each chunk notes which of its sides see each other through its air and water, and only the chunks the camera can see into through them are drawn, so a mountain full of caves costs no more than its outside until a tunnel opens onto one. The sun's shadows fall from every face, and so do lamps': a torch by a pillar leaves the ground behind it dark. A lamp keeps its shadow of the blocks round it, and draws it again only when a block in its reach is placed or dug out (see [[Lights]]). Leaves do not sway in lamps' shadows. Blocks light the world round them too, as the GI's rays see them.

Water's faces are drawn after the rest of the scene, with the sea and Pools: every face of the water in the chunks the camera sees, from either side, flowing water as high as it stands. Water casts no shadow, and the GI's rays pass through it.

## Faces of small cubes

Set **Voxels** and every face of the world's cubes is drawn as if built of small cubes: that many along a block's side, in one grid over the whole world, so faces side by side and round a corner line up.

- Each small cube is one colour: its part of the block's picture. Give a block a picture as many pixels across as Voxels, 16 for 16, and each pixel becomes a small cube.
- A small cube is sunk into the face where its part of the picture is darker than the picture is all over, so the mortar of a wall lies behind its bricks and the gaps of planks behind the planks. **Relief** is how many small cubes deep the darkest go: 0 leaves the face flat, a mosaic of squares.
- A face with no picture, only the block's colour, has small cubes sunk here and there, more together in some places than others, each a slightly different shade.

- A block's own **Relief** (its **Own Relief** in the Inspector, see [[Blocks]]) sinks its small cubes as deep as it says, in place of the world's: bricks deep in a world of shallow planks.
- A small cube sunk below others between it and the sun is in their shadow, so a low sun across a wall leaves its mortar dark.
- At a block's edge that meets the air, a small cube sunk there is cut out of the block's outline: the top of a wall seen against the sky is notched where its bricks sink. Where only part of a face's edge meets the air, as along a step beside a higher wall, its outline stays whole.

The small cubes are worked out as each face is drawn. The world's blocks, its mesh, its collision and what scripts read of it are the same with Voxels as without, and it costs nothing to change. The small cubes are cut into faces, never raised from them, and the shadows they cast on the ground round the block, as its depth, are the whole block's. Far enough off that a small cube is under a pixel across, the faces are drawn plain, as the same picture looks from there.

In the file, they are `voxels` and `relief`:

```toml
block_size = 1.0
voxels = 16
relief = 2.0
```

A Voxel Terrain, drawn smooth, takes Voxels and Relief too: where its ground faces nearly along an axis, its flat ground and its cliffs, it is drawn as small cubes as a cube's top or side would be, and plain ground on the slopes between, the one fading into the other from about 26 to 37 degrees off the axis.

## Blocks from scripts

A script reads the rooms of a world's caves with **Caves** (see [[Caves#Caves from scripts|Caves from scripts]]).

**Blocks** in a script asks which block is where and changes them, in every Block World a change reaches. A script names a block by its `Block`, a field picked in the Inspector, which is the same block in every world.

```csharp
public Block Stone;

// Break the block the player looks at, or put stone against it.
if (Blocks.Raycast(eye.Position, eye.Forward, out var hit, 8f))
{
    if (fire) Blocks.Break(hit);
    if (use) Blocks.Place(hit, Stone);
}

// A shell's blast: every block within 2 m gone.
Blocks.Break(impact, 2f);
```

| Call | What it does |
| --- | --- |
| `Blocks.All` | Every block of the project |
| `Blocks.DefinitionAt(position)` | The block at a point, as it is drawn: grass under a block is its Covered block (see [[Blocks#Grass under a block]]); `Block.None` for air |
| `Blocks.Raycast(origin, direction, out hit, maxDistance)` | The first block a ray meets: its Obj, point, face, the block's middle, and `hit.Definition`, the block it is. A [[Blocks#Blocks of parts|block of parts]] is met where its parts are: a slab lying low on its top, half a block down |
| `Blocks.Set(position, block)` | Sets one block |
| `Blocks.FloorHeight(position)` | How high the top of a generated world's [[Block Worlds#The floor|floor]] stands, in metres: nothing changes a block there or under it. NaN where no world has one |
| `Blocks.Fill(from, to, block)` | Sets every block in a box |
| `Blocks.Ball(middle, radius, block)` | Sets every block in a ball |
| `Blocks.Break(middle, radius)` | Takes away every block in a ball |
| `Blocks.Place(hit, block)` and `Blocks.Break(hit)` | Puts a block against the face a ray met, or takes away the block it met |

A ray passes through water to what lies behind it, as a hand reaching into a pond does, and a block placed where water is takes the water's place. Pass `liquids: true` to **Blocks.Raycast** to meet the water instead, as a bucket does.

Any block of the project can be placed in any world: one that has not held it numbers it then. A game writes no world's file, so that number lasts as long as the game runs.

Breaking by a block's rules, how long it takes with a tool, what it drops, and items that place blocks are in [[Blocks and Items from Scripts]].

### Doors, levers and how blocks stand

A script uses a block as a player does, and reads and sets how a [[Blocks#Blocks of parts|block of parts]] stands:

```csharp
public Block Door;
public Block Stairs;

// Open the door the player looks at; a listener may keep it locked.
if (Blocks.Raycast(eye.Position, eye.Forward, out var hit, 4f))
{
    Blocks.Use(hit, Obj);
}

// A stair facing east, upside down, and a door turned as the player looks.
Blocks.Set(at, Stairs, new BlockState(BlockFacing.East, BlockHalf.Upper));
Blocks.Place(hit, Door, eye.Forward);

// A lever opening a gate across the yard.
Blocks.Link(lever, gate);
```

| Call | What it does |
| --- | --- |
| `Blocks.Use(position, user)` and `Blocks.Use(hit, user)` | Uses a block: opens a door with its pair, turns a lever, presses a button. False where it is no block that is used |
| `Blocks.Using`, `Blocks.Used` | Before a block is used, with `Cancel` to leave it as it is; after, with what it did and whether it is open now |
| `Blocks.StateAt(position)` | How the block there stands: its `Facing`, `Half`, `Open`, `On` and `Hinge` |
| `Blocks.SetState(position, state, animate)` | The block there stood another way. Only opening or shutting moves by its motion, with its pair and what a lever drives |
| `Blocks.Set(position, block, state)` | Sets a block standing a way |
| `Blocks.Place(hit, block, looking)` | Puts a block against the face a ray met, standing as someone looking that way puts it down, a door with its upper block |
| `BlockState.Placed(shape, hit, looking)` | How a block of a shape would stand put down so |
| `Blocks.Link(from, to)`, `Blocks.Unlink(from, to)`, `Blocks.LinksFrom(from)` | A lever, button or other part of a circuit's links to the blocks it drives |
| `Blocks.Powered(position)` | Whether a signal reaches the block there: a part of a circuit that is on, or a door a circuit opens (see [[Blocks#Signals\|Signals]]) |
| `block.Shape`, `block.IsUsable`, `block.Signal` | A block's shape, whether a player can use it, and its part in a circuit |

A block's [[Blocks and Items from Scripts#Rules of your own|rules of its own]] answer `CanUse`, to keep a door locked until its key is carried, and hear `OnUsed`.

Using a block gives the same changes on every machine that has the same blocks: in a game over the network, send where a player used a block, and use it there on each machine, or send the changes from `Blocks.CaptureEdits` to a player who joins. How each block stands, and the links, are in those changes.

### Blocks by number

Every call also takes a block's number in its world, from 1, with 0 for air: `Blocks.At(position)`, `hit.Block`, `Blocks.Set(position, 3)`. A number is one world's own. For a block the world first held while the game ran, it is this machine's own too, so over the network send the `Block`, or the item that places it, never its number.

Physics and drawing follow a change at once: only the chunks it changed are made again, and those beside them whose faces it meets. A save of the scene keeps what scripts changed, as only what differs from the world as its level built it, and `Blocks.CaptureEdits` and `Blocks.ApplyEdits` give the same bytes to a player joining a game. The bytes say which block each number given in play is, so they read in a game that numbered its blocks another way.

## Collision

A world of blocks collides as it is drawn: physics stands things on its blocks, a mesh for each chunk, and rays from **Physics.Raycast** meet them, its Obj as what they hit. Its blocks of parts collide as their boxes stand, fences and walls a block and a half high, and a character on it steps up half a block by itself, at any pace (see [[Blocks#Blocks of parts|Blocks of parts]]): so it walks up ground laid in [[Block Worlds#Half steps|half steps]] and jumps up a whole block. It needs no Collider. Its Obj's **Layer** is its blocks' layer. Its water does not collide: things fall into it, and those with Buoyancy float.
