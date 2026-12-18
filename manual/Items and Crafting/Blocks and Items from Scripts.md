---
order: 4
---

A block's rules and an item's are applied by a few calls on **Blocks**, so a script that digs and builds is short:

```csharp
private readonly BlockMiner miner = new();

if (Blocks.Raycast(eye, forward, out var hit, 6f))
{
    // Dig while the button is held: true on the frame the block breaks.
    if (Input.Held(dig) && miner.Dig(hit, held, out var drops)) inventory.Add(drops);
    // Put down what the hand holds.
    if (Input.Pressed(use) && held != null && Blocks.Place(hit, held)) inventory.SpendHeld();
}
else
{
    miner.Stop();
}
```

`held` is the `Item` in the player's hand, or null for a bare hand.

## What a block says

`hit.Definition` is the [[Blocks|block]] a ray met, and a `Block` field in the Inspector picks one. `Blocks.All` is every block of the project, to fill a creative menu or look one up by name.

| Member | What it gives |
| --- | --- |
| `Name`, `Color`, `IsLiquid` | What it is called, its colour, and whether it is a liquid |
| `Hardness`, `Unbreakable`, `Tool`, `Tier` | Its rules, as its Inspector has them |
| `Chops`, `Fells`, `IsSapling` | For a log, how many hits cut it through and whether that fells its tree; whether it is a sapling |
| `Covered` | The block it shows as while a block lies on it, as grass shows as dirt; `Block.None` for itself always (see [[Blocks#Grass under a block]]) |
| `Drops` | What it drops: each an item, the fewest and most of it, and its chance |
| `BreakSound`, `PlaceSound`, `StepSound` | Its sounds |
| `Data<T>()` | Its Data asset, as your own type |
| `BreakTime(held)` | How many seconds it takes to break with that item in hand |
| `DropsFor(held)` | Whether that item gets its drops |

A colour a world keeps itself, as a model of small blocks brings, has no rules: its `Definition` is `Block.None`, and it breaks at once and drops nothing.

## Digging

| Call | What it does |
| --- | --- |
| `Blocks.Mine(hit, held)` | Breaks the block by its rules, at once: rolls its drops for the tool held, plays its sound, and gives the drops as `ItemStack`s |
| `BlockMiner.Dig(hit, held, out drops)` | Counts the time the block takes, and mines it once that has passed: call it every frame the dig button is held |
| `miner.Progress` | How far through the block it is, from 0 to 1, for a bar or cracks |
| `miner.Stop()` | Leaves the block: the next Dig starts from nothing |

An unbreakable block is never mined. `Blocks.Break(hit)` still takes it away, as it takes any block, whatever its rules: that one is for your own tools and the editor's.

## Chopping and felling

A [[Blocks#Logs|log]] that chops is mined a slice at a time by the same calls: `Blocks.Mine` takes a slice off it and gives nothing until the last, and a `BlockMiner` takes a share of the log's break time for each slice, starting again after each. Its last cuts it through, drops what the log drops, and brings the tree over it down, falling away from the face the ray met. So a miner that digs needs nothing more to cut trees down.

For an axe of your own:

| Call | What it does |
| --- | --- |
| `Trees.Chop(hit, away)` | A slice off the log a ray met, or its last, felling the tree, falling `away`; what it did, as a `ChopResult` |
| `Trees.Fell(hit, away)` | Cuts the log through at once and brings the tree down: whether one came down |
| `Trees.SlicesLeft(hit)` | How many more times the log is mined before it is cut through |
| `Trees.Away(hit)` | The way along the ground away from the face the ray met |
| `Trees.Felled` | Raised once a tree has landed and broken: where it was cut, the way it fell, where it landed, and its `Drops` |
| `Trees.Wither(at)` | Withers the leaf at a point now, dropping what it drops: whether there was a block there |
| `Trees.Withering` | How many leaves are withering now, those no log holds since a log near them was taken out |

```csharp
// Give the player the logs of every tree they fell, wherever they land.
Trees.Felled += tree =>
{
    foreach (var drop in tree.Drops)
    {
        inventory.Add(ItemDrops.Take(drop));
    }
};
```

## Items on the ground

What a felled tree breaks into lies on the ground, each an `ItemDrop`: its `Item`, its `Count` and its `Position`. Drop your own with `ItemDrops.Drop(item, count, at, velocity)`, find those near a point with `ItemDrops.Near(at, radius)`, and take one up with `ItemDrops.Take(drop)`, which gives it as an `ItemStack`. `ItemDrops.Collect(at, radius)` takes up every one within reach at once.

The easy way is **Item Pickup**, under **Add Component**: on a player, it takes up the items within its **Radius** as it walks over them, and raises `PickedUp` with each stack, for the player's inventory to take:

```csharp
GetBehaviour<ItemPickup>().PickedUp += stack => inventory.Add(stack);
```

A drop can be taken up half a second after it falls, and goes after five minutes. A save of the scene keeps the drops lying in each world of blocks with that world's changes, and so does `Blocks.CaptureEdits`, so a player who joins sees them too (see [[Block Worlds#Trees that come down|Trees that come down]]).

## Items a block holds

A block with **Holds** on in its settings holds one item at a time, standing on its top: a book on a shelf, a sword on a stand. Put one there with `Blocks.Hold(position, item, count)`, find what a block holds with `Blocks.HeldAt(position)`, and take it with `ItemDrops.Take`:

```csharp
if (Blocks.HeldAt(hit.Middle) is { IsValid: true } held)
{
    inventory.Add(ItemDrops.Take(held));
}
else if (Blocks.Holds(hit.Middle))
{
    Blocks.Hold(hit.Middle, inventory.Selected.Item, 1);
}
```

An item a block holds stays as long as it is there: it does not go after five minutes, and an Item Pickup does not take it up. Break the block, and the item falls and lies as any drop. A save keeps it held, with the world's changes.

## A block's model

A block with a **Model** is drawn by an Obj made for it (see [[Blocks#A model as a block|A model as a block]]). `Blocks.ModelAt(position)` gives that Obj, from the frame after the block is put down; one that is not valid where the block is drawn as its own faces:

```csharp
if (Blocks.ModelAt(hit.Middle) is { IsValid: true } chest)
{
    chest.GetComponent<ModelRenderer>().Glow = 2f;
}
```

The Obj goes with the block. Opening and shutting the block plays its **Open clip** on it.

## Saplings

A [[Blocks#Saplings|sapling]] item put down with `Blocks.Place` takes root only where its plant can grow, and is false where it cannot. For the rest:

| Call | What it does |
| --- | --- |
| `Saplings.Plant(block, at)` | Plants a sapling on the ground under a point, where it has room and light: whether it took root |
| `Saplings.Grow(at)` | Grows the sapling at a point to its next stage now, where it has room |
| `Saplings.All` | Every sapling growing: where it stands and how far grown, from 0 to 1 |

## Placing

`Blocks.Place(hit, item)` puts down the block the item **Places** against the face the ray met, with its sound. It is false, and does nothing, for an item that places none or where there is no room. Taking one of the item from whoever holds it, and giving them what it **Leaves**, is the caller's to do, since only the caller knows what holds it.

## Liquids and buckets

A ray passes through liquids unless you ask it to meet them, and a block goes down through water, taking its place. To take a liquid up, cast the ray with liquids met and call `Blocks.Scoop`:

```csharp
if (Blocks.Raycast(eye, forward, out var wet, 6f, liquids: true) && Blocks.Scoop(wet, held) is { } full)
{
    inventory.TurnHeldInto(full);   // the bucket is a bucket of water now
}
```

`Scoop` gives the item that places that liquid and leaves the held one, and takes the liquid's block away. It gives null for an item that holds no liquid, and for water that is running rather than at rest.

## Recipes

```csharp
// What the items in a grid two wide make, by hand.
var recipe = Recipes.Match(grid, 2);
if (recipe != null) made = recipe.Makes;
```

`grid` is the grid's places row by row from the top left, each an `Item` or null, or each an `ItemStack`. Give a [[Tool Kinds and Stations#Stations|station]] as the third argument to match the recipes made there too. `Recipes.All` is every recipe, `Recipes.For(item)` those that make an item, and `Recipes.Add` adds one made in code.

## Hearing what happens

| Event | When |
| --- | --- |
| `Blocks.Mining` | A block is about to be mined: change `Drops`, or set `Cancel` to leave it where it is |
| `Blocks.Mined` | A block was mined |
| `Blocks.Placed` | An item put a block down |

They are raised by `Blocks.Mine` and `Blocks.Place(hit, item)`, not by the plain `Set`, `Fill` and `Break`.

## Rules of your own

For a block that breaks or drops by rules of its own, derive a data asset from `BlockRules` and give it to the block as its **Data**:

```csharp
[CreateAsset("Blocks/Ore Rules")]
public sealed class OreRules : BlockRules
{
    public Item? Gem;

    public override void Drops(Block block, Item? held, List<ItemStack> drops)
    {
        if (Gem != null && Random.Shared.NextSingle() < 0.05f) drops.Add(new ItemStack(Gem));
    }
}
```

`BreakTime`, `Drops`, `OnMined` and `OnPlaced` each start from the block's own answer, so override only what differs.

For a block a player uses (see [[Blocks#Blocks you use|Blocks you use]]), `CanUse` says whether it may be used now, and `OnUsed` hears that it was. A door that opens only for whoever carries its key, `Keyring` being a behaviour of the game's own:

```csharp
[CreateAsset("Blocks/Locked Door")]
public sealed class LockedDoor : BlockRules
{
    public Item? Key;

    public override bool CanUse(BlockUse use) => Key == null || use.User.GetBehaviour<Keyring>()?.Holds(Key) == true;

    public override void OnUsed(BlockUse use) => Log.Info($"{use.User.Name} opened the door: {use.Now}");
}
```

## Over the network

Decide on the server: call `Blocks.Mine` and `Blocks.Place` there, and tell the others which `Block` or `Item` went where. A tree felled on the server is gone from the others' worlds with its block changes, but they do not see it fall, and the items it broke into lie on the server alone: tell the others, or give the items there. A block's number in a world is that machine's own where the world first held the block in play, so it is never what to send.
