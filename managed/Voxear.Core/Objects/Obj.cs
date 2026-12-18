using System;
using System.Diagnostics.CodeAnalysis;
using System.Numerics;
using Voxear.Interop;
using Voxear.Scripting;

namespace Voxear;

/// <summary>
/// A thing in a scene, like a GameObject. It is a handle to an engine entity rather than a class,
/// so passing one around never allocates, and an Obj whose entity is gone simply stops being valid.
/// It is called Obj rather than Object because Object collides with System.Object in every file
/// that uses System.
/// </summary>
public readonly partial struct Obj : IEquatable<Obj>
{
	public static readonly Obj None = default;

	internal Obj(ulong id)
	{
		Id = id;
	}

	/// <summary>False for None. The engine treats generation zero as the null entity.</summary>
	public bool IsValid => (Id >> 32) != 0;

	public string Name => IsValid ? Native.ObjName(Id) : string.Empty;

	/// <summary>The first Obj with this name, or None, like GameObject.Find. It looks through every Obj, so keep what it finds.</summary>
	public static Obj Find(string name)
	{
		var found = Native.FindObjs(name);
		return found.Length > 0 ? new Obj(found[0]) : None;
	}

	/// <summary>Every Obj with this name, oldest first.</summary>
	public static Obj[] FindAll(string name)
	{
		return Array.ConvertAll(Native.FindObjs(name), id => new Obj(id));
	}

	/// <summary>
	/// A copy of an Obj and every Obj under it, where the original is in the world, at the top of the hierarchy. Its
	/// components are copied as they are now; its behaviours start afresh, with their fields as the original's scene or
	/// prefab set them, and an Obj field pointing inside the original points inside the copy.
	/// </summary>
	public static Obj Instantiate(Obj original)
	{
		return original.IsValid ? Copy(original, PlacedAt(original.WorldPosition, original.WorldRotation), true, None) : None;
	}

	/// <summary>A copy under a parent, placed relative to it as the original is to its own.</summary>
	public static Obj Instantiate(Obj original, Obj parent)
	{
		return Copy(original, null, false, parent);
	}

	/// <summary>A copy at a position and rotation in the world. Its root keeps the original's scale.</summary>
	public static Obj Instantiate(Obj original, Vector3 position, Quaternion rotation)
	{
		return Copy(original, PlacedAt(position, rotation), true, None);
	}

	/// <summary>A copy under a parent, at a position and rotation in the world.</summary>
	public static Obj Instantiate(Obj original, Vector3 position, Quaternion rotation, Obj parent)
	{
		return Copy(original, PlacedAt(position, rotation), true, parent);
	}

	/// <summary>
	/// The Obj's own switch, as Unity's activeSelf and SetActive. Off, the Obj and everything under it do nothing: they
	/// neither draw nor collide nor play, and their behaviours get OnDisable, then OnEnable once it is back on.
	/// </summary>
	public bool Active
	{
		get { return NativeSwitches.Active(this); }
		set { NativeSwitches.SetActive(this, value); }
	}

	/// <summary>Whether the Obj and every Obj above it are on, as Unity's activeInHierarchy.</summary>
	public bool ActiveInHierarchy => NativeSwitches.ActiveInHierarchy(this);

	/// <summary>
	/// Whether one of the Obj's engine components is switched on, as Unity's enabled. True when it has none, as nothing
	/// is switched off. An Obj that is off keeps its components' switches as they are.
	/// </summary>
	public bool IsEnabled(EngineComponent component)
	{
		return NativeSwitches.Enabled(this, component);
	}

	/// <summary>Switches one of the Obj's engine components on or off. Off, it keeps its values, to come back as it was.</summary>
	public void SetEnabled(EngineComponent component, bool enabled)
	{
		NativeSwitches.SetEnabled(this, component, enabled);
	}

	/// <summary>
	/// Position, rotation and scale relative to the parent, or to the world for an Obj without one. An Obj that
	/// FixedUpdate or physics moves is, outside FixedUpdate, part-way between where the last two fixed steps left it,
	/// so it moves evenly on a display faster than they come; inside FixedUpdate it is where they left it.
	/// </summary>
	public Transform Transform
	{
		get { return Native.GetTransform(Id); }
		set { Native.SetTransform(Id, value); }
	}

	/// <summary>Relative to the parent, like Unity's localPosition. WorldPosition is in world space.</summary>
	public Vector3 Position
	{
		get { return Transform.Position; }
		set { Transform = Transform with { Position = value }; }
	}

	/// <summary>Relative to the parent, like Unity's localRotation. WorldRotation is in world space.</summary>
	public Quaternion Rotation
	{
		get { return Transform.Rotation; }
		set { Transform = Transform with { Rotation = value }; }
	}

	/// <summary>Where the Obj is in the world, through all its parents, as of now. Like Unity's position.</summary>
	public Vector3 WorldPosition => Native.GetWorldTransform(Id).Position;

	/// <summary>The Obj's rotation in the world, through all its parents. Like Unity's rotation.</summary>
	public Quaternion WorldRotation => Native.GetWorldTransform(Id).Rotation;

	/// <summary>
	/// The Obj this one is inside, or None for one at the top of its scene. Setting it puts the Obj inside another, or
	/// at the top with None, keeping it where it is in the world, as SetParent does.
	/// </summary>
	public Obj Parent
	{
		get { return ObjHierarchy.ParentOf(this); }
		set { SetParent(value); }
	}

	/// <summary>
	/// The Objs directly inside this one, not those further in, in the order the engine itself goes through them. It
	/// asks the engine each time, so keep what it gives while it is still true.
	/// </summary>
	public Obj[] Children => ObjHierarchy.ChildrenOf(this);

	/// <summary>The engine entity the Obj is, for the ECS: the same handle, with its components.</summary>
	public Entity Entity => new Entity(Id);

	/// <summary>The direction the Obj faces in the world: its +Z, as Unity's transform.forward.</summary>
	public Vector3 Forward => WorldRotation.Forward;

	public Vector3 Right => WorldRotation.Right;

	public Vector3 Up => WorldRotation.Up;

	internal ulong Id { get; }

	/// <summary>
	/// Puts the Obj, and everything inside it, inside another Obj, or at the top of its scene with None, as a boat takes
	/// a passenger aboard and lets them off. With keepWorldPlace it stays where it is in the world, its Position and
	/// Rotation worked out again from the new parent, and physics sees no move; without, it keeps its Position and
	/// Rotation, so it is set down at once where they put it in its new parent, as through a Portal. Throws when the
	/// parent is the Obj itself or inside it, is in another dimension, or is in another scene than an Obj a scene
	/// loaded.
	/// </summary>
	public void SetParent(Obj parent, bool keepWorldPlace = true)
	{
		ObjHierarchy.SetParent(this, parent, keepWorldPlace);
	}

	/// <summary>Turns the Obj so it faces a point in the world, keeping its up towards Vector3.Up.</summary>
	public void LookAt(Vector3 target)
	{
		LookAt(target, Vector3.Up);
	}

	/// <summary>Turns the Obj so it faces a point in the world, keeping its up as close to up as it can.</summary>
	public void LookAt(Vector3 target, Vector3 up)
	{
		var world = Native.GetWorldTransform(Id);
		var direction = target - world.Position;
		if (direction.LengthSquared() < 1e-10f)
		{
			return;
		}

		// The parent's rotation is what is left of the world rotation once the local one is taken off.
		var parent = world.Rotation * Quaternion.Inverse(Rotation);
		Rotation = Quaternion.Normalize(Quaternion.Inverse(parent) * Quaternion.LookRotation(direction, up));
	}

	/// <summary>
	/// Destroys this Obj and everything under it at the end of the frame, after their behaviours' OnDisable and
	/// OnDestroy, like Destroy(gameObject). They stop rendering straight away.
	/// </summary>
	public void Destroy()
	{
		if (IsValid)
		{
			Native.DestroyObj(Id);
		}
	}

	/// <summary>Attaches a new behaviour and runs its Awake and OnEnable before returning, like AddComponent.</summary>
	public T AddBehaviour<T>() where T : Behaviour
	{
		var handle = Native.AddBehaviour(Id, typeof(T).FullName!);
		if (handle < 0)
		{
			throw new InvalidOperationException($"Could not add {typeof(T).Name} to {this}.");
		}

		Activation.Run(new[] { (uint)handle });
		return (T)BehaviourTable.Get((uint)handle)!;
	}

	/// <summary>The first behaviour on this Obj that is a T, or null. Like GetComponent, it finds subclasses too.</summary>
	public T? GetBehaviour<T>() where T : Behaviour
	{
		return GetBehaviour(typeof(T)) as T;
	}

	/// <summary>The first behaviour on this Obj that is a type, or implements an interface, or null.</summary>
	public Behaviour? GetBehaviour(Type type)
	{
		foreach (var handle in Native.Behaviours(Id))
		{
			if (BehaviourTable.Get(handle) is { } behaviour && type.IsInstanceOfType(behaviour))
			{
				return behaviour;
			}
		}
		return null;
	}

	public bool TryGetBehaviour<T>([NotNullWhen(true)] out T? behaviour) where T : Behaviour
	{
		behaviour = GetBehaviour<T>();
		return behaviour != null;
	}

	/// <summary>
	/// Gives the Obj a component, the data systems work on, so a behaviour can hand an Obj to a system:
	/// <c>Obj.Add(new Spin { Speed = 90f })</c>. Returns the Obj, so adds chain.
	/// </summary>
	public Obj Add<T>(T value) where T : unmanaged, IComponent
	{
		Entity.Add(value);
		return this;
	}

	/// <summary>Gives the Obj the component with every field zero.</summary>
	public Obj Add<T>() where T : unmanaged, IComponent
	{
		Entity.Add<T>();
		return this;
	}

	public bool Has<T>() where T : unmanaged, IComponent
	{
		return Entity.Has<T>();
	}

	/// <summary>A copy of the component's value. Throws when the Obj has none; TryGet does not.</summary>
	public T Get<T>() where T : unmanaged, IComponent
	{
		return Entity.Get<T>();
	}

	public bool TryGet<T>(out T value) where T : unmanaged, IComponent
	{
		return Entity.TryGet(out value);
	}

	/// <summary>Writes the component's value in place.</summary>
	public void Set<T>(T value) where T : unmanaged, IComponent
	{
		Entity.Set(value);
	}

	public Obj Remove<T>() where T : unmanaged, IComponent
	{
		Entity.Remove<T>();
		return this;
	}

	/// <summary>The Obj's Collider, its shape for physics. Not valid when it has none.</summary>
	public Collider Collider => new Collider(this);

	/// <summary>Gives the Obj a Collider of a shape, unless it has one, and returns it.</summary>
	public Collider AddCollider(ColliderShape shape = ColliderShape.Box)
	{
		NativePhysics.Set(this, NativePhysics.ColliderAdd, new Vector4((int)shape, 0f, 0f, 0f));
		return new Collider(this);
	}

	/// <summary>The Obj's Rigidbody, which hands it to physics. Not valid when it has none.</summary>
	public Rigidbody Rigidbody => new Rigidbody(this);

	/// <summary>Gives the Obj a Rigidbody, unless it has one, and returns it. It needs a Collider too, for a shape.</summary>
	public Rigidbody AddRigidbody()
	{
		NativePhysics.Set(this, NativePhysics.BodyAdd, Vector4.Zero);
		return new Rigidbody(this);
	}

	/// <summary>The Obj's Buoyancy, which floats it on the water. Not valid when it has none.</summary>
	public Buoyancy Buoyancy => new Buoyancy(this);

	/// <summary>Gives the Obj a Buoyancy, unless it has one, and returns it. It needs a Rigidbody and a Collider too.</summary>
	public Buoyancy AddBuoyancy()
	{
		NativePhysics.Set(this, NativePhysics.BuoyancyAdd, Vector4.Zero);
		return new Buoyancy(this);
	}

	/// <summary>The Obj's Light. Not valid when it has none.</summary>
	public Light Light => new Light(this);

	/// <summary>Gives the Obj a Light of a kind, with that kind's usual settings, unless it has one, and returns it.</summary>
	public Light AddLight(LightKind kind = LightKind.Point)
	{
		NativeLights.Set(this, NativeLights.Add, new Vector4((int)kind, 0f, 0f, 0f));
		return new Light(this);
	}

	/// <summary>The Obj's Particle System. Not valid when it has none.</summary>
	public ParticleSystem Particles => new ParticleSystem(this);

	/// <summary>Gives the Obj a Particle System with the usual settings, playing, unless it has one, and returns it.</summary>
	public ParticleSystem AddParticles()
	{
		NativeParticles.Set(this, NativeParticles.Add, Vector4.Zero);
		return new ParticleSystem(this);
	}

	/// <summary>The Obj's Force Field, which moves the particles round it. Not valid when it has none.</summary>
	public ForceField ForceField => new ForceField(this);

	/// <summary>Gives the Obj a Force Field with the usual settings, unless it has one, and returns it.</summary>
	public ForceField AddForceField()
	{
		NativeComponent.Set(NativeComponent.ForceField, this, NativeComponent.Add, Vector4.Zero);
		return new ForceField(this);
	}

	/// <summary>The Obj's Smoke. Not valid when it has none.</summary>
	public Smoke Smoke => new Smoke(this);

	/// <summary>Gives the Obj a Smoke with the usual settings, unless it has one, and returns it. It starts next frame; turn PlayOnStart off first to start it later with Play.</summary>
	public Smoke AddSmoke()
	{
		NativeSmoke.Set(this, NativeSmoke.Add, Vector4.Zero);
		return new Smoke(this);
	}

	/// <summary>The Obj's Camera. Not valid when it has none.</summary>
	public Camera Camera => new Camera(this);

	/// <summary>Gives the Obj a Camera, unless it has one, and returns it.</summary>
	public Camera AddCamera()
	{
		NativeComponent.Set(NativeComponent.Camera, this, NativeComponent.Add, Vector4.Zero);
		return new Camera(this);
	}

	/// <summary>The Obj's Camera Rig, which keeps a group of Objs in view. Not valid when it has none.</summary>
	public CameraRig CameraRig => new CameraRig(this);

	/// <summary>Gives the Obj a Camera Rig with no targets yet, unless it has one, and returns it.</summary>
	public CameraRig AddCameraRig()
	{
		NativeComponent.Set(NativeComponent.CameraRig, this, NativeComponent.Add, Vector4.Zero);
		return new CameraRig(this);
	}

	/// <summary>
	/// Shows <paramref name="camera"/>'s picture on this Obj's mesh, glowing as a screen does, <paramref name="brightness"/>
	/// times as bright; Camera.None takes it off. The camera draws into a picture of its own (Camera.PictureSize).
	/// </summary>
	public void ShowCameraPicture(Camera camera, float brightness = 1f)
	{
		NativeComponent.Set(NativeComponent.Camera, this, 32, NativeComponent.ValueOf(camera.Obj));
		if (camera.Obj.IsValid)
		{
			NativeComponent.Set(NativeComponent.Camera, this, 33, new Vector4(brightness, 0f, 0f, 0f));
		}
	}

	/// <summary>The Obj's Model Renderer, which draws a model whole and tints it. Not valid when it has none.</summary>
	public ModelRenderer Model => new ModelRenderer(this);

	/// <summary>
	/// Has the Obj draw a model whole, giving it a Model Renderer when it has none, and returns it. A model that
	/// cannot be read is logged, and the Model Renderer returned is not valid.
	/// </summary>
	public ModelRenderer AddModel(ModelAsset model)
	{
		ModelRenderer.Draw(this, model);
		return new ModelRenderer(this);
	}

	/// <summary>The bones of the model the Obj draws, posed as they are this frame. Not valid when it draws none with bones.</summary>
	public Skeleton Skeleton => new Skeleton(this);

	/// <summary>
	/// The box round the mesh the Obj draws, where the Obj is in the world: its corners in the mesh's own space, placed,
	/// turned and scaled as the Obj is. Null when it draws no mesh, before its mesh has loaded, and in a game with no
	/// window to draw in.
	/// </summary>
	public OrientedBox? MeshBox => MeshBoxes.Of(this);

	/// <summary>The Obj's First-Person View. Not valid when it has none.</summary>
	public FirstPersonView FirstPersonView => new FirstPersonView(this);

	/// <summary>Gives the Obj a First-Person View, unless it has one, and returns it.</summary>
	public FirstPersonView AddFirstPersonView()
	{
		NativeComponent.Set(NativeComponent.FirstPersonView, this, NativeComponent.Add, Vector4.Zero);
		return new FirstPersonView(this);
	}

	/// <summary>The Obj's UI Panel, which shows a UI document in the world. Not valid when it has none.</summary>
	public UiPanel UiPanel => new UiPanel(this);

	/// <summary>Gives the Obj a UI Panel, unless it has one, and returns it. Its document is picked in the Inspector.</summary>
	public UiPanel AddUiPanel()
	{
		NativeComponent.Set(NativeComponent.UiPanel, this, NativeComponent.Add, Vector4.Zero);
		return new UiPanel(this);
	}

	/// <summary>The Obj's Screen UI, which shows a UI document over the game's view. Not valid when it has none.</summary>
	public ScreenUi ScreenUi => new ScreenUi(this);

	/// <summary>Gives the Obj a Screen UI, unless it has one, and returns it. Its document is picked in the Inspector.</summary>
	public ScreenUi AddScreenUi()
	{
		NativeComponent.Set(NativeComponent.ScreenUi, this, NativeComponent.Add, Vector4.Zero);
		return new ScreenUi(this);
	}

	/// <summary>The Obj's Localized Text, which shows a key's text in its UI document. Not valid when it has none.</summary>
	public LocalizedText LocalizedText => new LocalizedText(this);

	/// <summary>Gives the Obj a Localized Text, unless it has one, and returns it.</summary>
	public LocalizedText AddLocalizedText()
	{
		NativeComponent.Set(NativeComponent.LocalizedText, this, NativeComponent.Add, Vector4.Zero);
		return new LocalizedText(this);
	}

	/// <summary>The Obj's Map, which shows the Block World as a minimap and a map. Not valid when it has none.</summary>
	public Map Map => new Map(this);

	/// <summary>Gives the Obj a Map, unless it has one, and returns it.</summary>
	public Map AddMap()
	{
		NativeComponent.Set(NativeComponent.Map, this, NativeComponent.Add, Vector4.Zero);
		return new Map(this);
	}

	/// <summary>The Obj's Map Marker, which marks it on every map. Not valid when it has none.</summary>
	public MapMarker MapMarker => new MapMarker(this);

	/// <summary>Gives the Obj a Map Marker, unless it has one, and returns it.</summary>
	public MapMarker AddMapMarker()
	{
		NativeComponent.Set(NativeComponent.MapMarker, this, NativeComponent.Add, Vector4.Zero);
		return new MapMarker(this);
	}

	/// <summary>The Obj's Portal, an opening onto the place another Portal stands in. Not valid when it has none.</summary>
	public Portal Portal => new Portal(this);

	/// <summary>Gives the Obj a Portal, unless it has one, and returns it.</summary>
	public Portal AddPortal()
	{
		NativeComponent.Set(NativeComponent.Portal, this, NativeComponent.Add, Vector4.Zero);
		return new Portal(this);
	}

	/// <summary>
	/// The Obj's Reflection Probe, whose box reflects what can be seen from its middle. Not valid when it has none.
	/// </summary>
	public ReflectionProbe ReflectionProbe => new ReflectionProbe(this);

	/// <summary>Gives the Obj a Reflection Probe, captured once, unless it has one, and returns it.</summary>
	public ReflectionProbe AddReflectionProbe()
	{
		NativeComponent.Set(NativeComponent.ReflectionProbe, this, NativeComponent.Add, Vector4.Zero);
		return new ReflectionProbe(this);
	}

	/// <summary>
	/// The Obj's Water Wake, which tunes or stops the trail it leaves on water. Not valid when it has none; it still
	/// leaves one as its body does.
	/// </summary>
	public WaterWake WaterWake => new WaterWake(this);

	/// <summary>Gives the Obj a Water Wake, stirring the water as its body would, unless it has one, and returns it.</summary>
	public WaterWake AddWaterWake()
	{
		NativeComponent.Set(NativeComponent.WaterWake, this, NativeComponent.Add, Vector4.Zero);
		return new WaterWake(this);
	}

	/// <summary>
	/// The Obj's Dry Area, which keeps water out of its shape and holds its Bilge, the water standing in it; null when
	/// it has none. Set its Bilge with <c>ship.DryArea?.Bilge = depth;</c>.
	/// </summary>
	public DryArea? DryArea => DryArea.Of(this);

	/// <summary>
	/// The Obj's Voxel Volume, a box of small voxels; null when it has none. Give it to the <see cref="Voxels"/> calls
	/// that take one to change it alone.
	/// </summary>
	public VoxelVolume? VoxelVolume => VoxelVolume.Of(this);

	/// <summary>Gives the Obj a Dry Area, a box 2 by 2 by 4 metres with no Bilge, unless it has one, and returns it.</summary>
	public DryArea AddDryArea()
	{
		NativeComponent.Set(NativeComponent.DryArea, this, NativeComponent.Add, Vector4.Zero);
		return new DryArea(this);
	}

	/// <summary>The Obj's Post Volume, whose post-processing blends in round it; null when it has none.</summary>
	public PostVolume? PostVolume => PostVolume.Of(this);

	/// <summary>Gives the Obj a Post Volume, a box that changes nothing yet, unless it has one, and returns it.</summary>
	public PostVolume AddPostVolume()
	{
		NativeComponent.Set(NativeWhole.PostVolume, this, NativeComponent.Add, Vector4.Zero);
		return new PostVolume(this);
	}

	/// <summary>The Obj's Nav Area, which marks the ground in its box for navigation; null when it has none.</summary>
	public NavArea? NavArea => NavArea.Of(this);

	/// <summary>Gives the Obj a Nav Area, a box 4 by 2 by 4 metres marked Road, unless it has one, and returns it.</summary>
	public NavArea AddNavArea()
	{
		NativeWhole.AddOrRemoveWhole(NativeWhole.NavArea, this, true);
		return new NavArea(this);
	}

	/// <summary>The Obj's Nav Link, a way from it walking does not take; null when it has none.</summary>
	public NavLink? NavLink => NavLink.Of(this);

	/// <summary>Gives the Obj a Nav Link, a ladder two metres ahead both ways, unless it has one, and returns it.</summary>
	public NavLink AddNavLink()
	{
		NativeWhole.AddOrRemoveWhole(NativeWhole.NavLink, this, true);
		return new NavLink(this);
	}

	/// <summary>The Obj's Ground Fit, which shapes the ground of a world of blocks under it; null when it has none.</summary>
	public GroundFit? GroundFit => GroundFit.Of(this);

	/// <summary>Gives the Obj a Ground Fit, a 4 by 4 metre plot levelled at its height, unless it has one, and returns it.</summary>
	public GroundFit AddGroundFit()
	{
		NativeWhole.AddOrRemoveWhole(NativeWhole.GroundFit, this, true);
		return new GroundFit(this);
	}

	/// <summary>The Obj's Streams With Ground, which makes it come and go with its ground; null when it has none.</summary>
	public StreamsWithGround? StreamsWithGround => StreamsWithGround.Of(this);

	/// <summary>Gives the Obj a Streams With Ground, kept for later, unless it has one, and returns it.</summary>
	public StreamsWithGround AddStreamsWithGround()
	{
		NativeWhole.AddOrRemoveWhole(NativeWhole.StreamsWithGround, this, true);
		return new StreamsWithGround(this);
	}

	/// <summary>The Obj's Road, laid on the ground of a world of blocks along its points; null when it has none.</summary>
	public Road? Road => Road.Of(this);

	/// <summary>Gives the Obj a Road, two points 16 metres apart, graded, unless it has one, and returns it.</summary>
	public Road AddRoad()
	{
		NativeWhole.AddOrRemoveWhole(NativeWhole.Road, this, true);
		return new Road(this);
	}

	/// <summary>The Obj's Area Fill, an area of a world of blocks paved with blocks; null when it has none.</summary>
	public AreaFill? AreaFill => AreaFill.Of(this);

	/// <summary>Gives the Obj an Area Fill, a 12 metre square on the ground, unless it has one, and returns it.</summary>
	public AreaFill AddAreaFill()
	{
		NativeWhole.AddOrRemoveWhole(NativeWhole.AreaFill, this, true);
		return new AreaFill(this);
	}

	/// <summary>The Obj's Animator, which plays one clip on its model; null when it has none.</summary>
	public Animator? Animator => Animator.Of(this);

	/// <summary>Gives the Obj an Animator, playing no clip yet, unless it has one, and returns it.</summary>
	public Animator AddAnimator()
	{
		NativeWhole.AddOrRemoveWhole(NativeWhole.Animator, this, true);
		return new Animator(this);
	}

	/// <summary>The Obj's Placement, how much ground it takes up, its front and its door; null when it has none.</summary>
	public Placement? Placement => Placement.Of(this);

	/// <summary>Gives the Obj a Placement, 6 metres square facing +z, unless it has one, and returns it.</summary>
	public Placement AddPlacement()
	{
		NativeWhole.AddOrRemoveWhole(NativeWhole.Placement, this, true);
		return new Placement(this);
	}

	/// <summary>The Obj's Prefab Brush, which paints prefabs under it in the editor; null when it has none.</summary>
	public PrefabBrush? PrefabBrush => PrefabBrush.Of(this);

	/// <summary>Gives the Obj a Prefab Brush, unless it has one, and returns it.</summary>
	public PrefabBrush AddPrefabBrush()
	{
		NativeWhole.AddOrRemoveWhole(NativeWhole.PrefabBrush, this, true);
		return new PrefabBrush(this);
	}

	/// <summary>The Obj's World Area, a part of a world with tags; null when it has none.</summary>
	public WorldArea? WorldArea => WorldArea.Of(this);

	/// <summary>Gives the Obj a World Area, a 64 metre square round it, unless it has one, and returns it.</summary>
	public WorldArea AddWorldArea()
	{
		NativeWhole.AddOrRemoveWhole(NativeWhole.WorldArea, this, true);
		return new WorldArea(this);
	}

	/// <summary>The Obj's Area Defaults, its world's own data for each area tag; null when it has none.</summary>
	public AreaDefaults? AreaDefaults => AreaDefaults.Of(this);

	/// <summary>Gives the Obj Area Defaults, with none yet, unless it has them, and returns them.</summary>
	public AreaDefaults AddAreaDefaults()
	{
		NativeWhole.AddOrRemoveWhole(NativeWhole.AreaDefaults, this, true);
		return new AreaDefaults(this);
	}

	/// <summary>The Obj's Route, a way through the world of a kind; null when it has none.</summary>
	public Route? Route => Route.Of(this);

	/// <summary>Gives the Obj a Route, a road 40 metres long, unless it has one, and returns it.</summary>
	public Route AddRoute()
	{
		NativeWhole.AddOrRemoveWhole(NativeWhole.Route, this, true);
		return new Route(this);
	}

	/// <summary>The Obj's Distortion, which bends the picture behind it and splits its colours; null when it has none.</summary>
	public Distortion? Distortion => Distortion.Of(this);

	/// <summary>Gives the Obj a Distortion, unless it has one, and returns it.</summary>
	public Distortion AddDistortion()
	{
		NativeWhole.AddOrRemoveWhole(NativeWhole.Distortion, this, true);
		return new Distortion(this);
	}

	/// <summary>The Obj's Decal, a picture laid onto whatever stands in its box; null when it has none.</summary>
	public Decal? Decal => Decal.Of(this);

	/// <summary>Gives the Obj a Decal, unless it has one, and returns it.</summary>
	public Decal AddDecal()
	{
		NativeWhole.AddOrRemoveWhole(NativeWhole.Decal, this, true);
		return new Decal(this);
	}

	/// <summary>The Obj's Sprite Renderer, the sprite it draws; null when it has none.</summary>
	public SpriteRenderer? SpriteRenderer => SpriteRenderer.Of(this);

	/// <summary>Gives the Obj a Sprite Renderer, unless it has one, and returns it.</summary>
	public SpriteRenderer AddSpriteRenderer()
	{
		NativeWhole.AddOrRemoveWhole(NativeWhole.SpriteRenderer, this, true);
		return new SpriteRenderer(this);
	}

	/// <summary>The Obj's Sprite Animator, playing its sprite's frames; null when it has none.</summary>
	public SpriteAnimator? SpriteAnimator => SpriteAnimator.Of(this);

	/// <summary>Gives the Obj a Sprite Animator, unless it has one, and returns it.</summary>
	public SpriteAnimator AddSpriteAnimator()
	{
		NativeWhole.AddOrRemoveWhole(NativeWhole.SpriteAnimator, this, true);
		return new SpriteAnimator(this);
	}

	/// <summary>The Obj's Grid, how large its tilemaps' cells are; null when it has none.</summary>
	public Grid? Grid => Grid.Of(this);

	/// <summary>Gives the Obj a Grid, unless it has one, and returns it.</summary>
	public Grid AddGrid()
	{
		NativeWhole.AddOrRemoveWhole(NativeWhole.Grid, this, true);
		return new Grid(this);
	}

	/// <summary>The Obj's Tilemap, a layer of tiles in its Grid's cells; null when it has none.</summary>
	public Tilemap? Tilemap => Tilemap.Of(this);

	/// <summary>Gives the Obj a Tilemap, unless it has one, and returns it.</summary>
	public Tilemap AddTilemap()
	{
		NativeWhole.AddOrRemoveWhole(NativeWhole.Tilemap, this, true);
		return new Tilemap(this);
	}

	/// <summary>The Obj's Tilemap Collider 2D, which makes its tilemap's cells solid for 2D physics; null when it has none.</summary>
	public TilemapCollider2D? TilemapCollider2D => TilemapCollider2D.Of(this);

	/// <summary>Gives the Obj a Tilemap Collider 2D, unless it has one, and returns it.</summary>
	public TilemapCollider2D AddTilemapCollider2D()
	{
		NativeWhole.AddOrRemoveWhole(NativeWhole.TilemapCollider2D, this, true);
		return new TilemapCollider2D(this);
	}

	/// <summary>The Obj's 2D Light; null when it has none.</summary>
	public Light2D? Light2D => Light2D.Of(this);

	/// <summary>Gives the Obj a 2D Light, unless it has one, and returns it.</summary>
	public Light2D AddLight2D()
	{
		NativeWhole.AddOrRemoveWhole(NativeWhole.Light2D, this, true);
		return new Light2D(this);
	}

	/// <summary>The Obj's Shadow Caster 2D, whose outline blocks 2D lights; null when it has none.</summary>
	public ShadowCaster2D? ShadowCaster2D => ShadowCaster2D.Of(this);

	/// <summary>Gives the Obj a Shadow Caster 2D, unless it has one, and returns it.</summary>
	public ShadowCaster2D AddShadowCaster2D()
	{
		NativeWhole.AddOrRemoveWhole(NativeWhole.ShadowCaster2D, this, true);
		return new ShadowCaster2D(this);
	}

	/// <summary>The Obj's Pixel Perfect Camera, which keeps its camera's pixels whole; null when it has none.</summary>
	public PixelPerfectCamera? PixelPerfectCamera => PixelPerfectCamera.Of(this);

	/// <summary>Gives the Obj a Pixel Perfect Camera, unless it has one, and returns it.</summary>
	public PixelPerfectCamera AddPixelPerfectCamera()
	{
		NativeWhole.AddOrRemoveWhole(NativeWhole.PixelPerfectCamera, this, true);
		return new PixelPerfectCamera(this);
	}

	/// <summary>The Obj's Route Stop, a place on a route; null when it has none.</summary>
	public RouteStop? RouteStop => RouteStop.Of(this);

	/// <summary>Gives the Obj a Route Stop, unless it has one, and returns it.</summary>
	public RouteStop AddRouteStop()
	{
		NativeWhole.AddOrRemoveWhole(NativeWhole.RouteStop, this, true);
		return new RouteStop(this);
	}

	/// <summary>The Obj's Walkable, which has its still collider walked on in a world of blocks; null when it has none.</summary>
	public Walkable? Walkable => Walkable.Of(this);

	/// <summary>Gives the Obj a Walkable, unless it has one, and returns it.</summary>
	public Walkable AddWalkable()
	{
		NativeWhole.AddOrRemoveWhole(NativeWhole.Walkable, this, true);
		return new Walkable(this);
	}

	/// <summary>The Obj's LOD Group; null when it has none.</summary>
	public LodGroup? LodGroup => LodGroup.Of(this);

	/// <summary>The Obj's Foliage, one plant drawn wherever its plants grow; null when it has none.</summary>
	public FoliageRenderer? FoliageRenderer => FoliageRenderer.Of(this);

	/// <summary>The Obj's Wind Zone; null when it has none.</summary>
	public WindZone? WindZone => WindZone.Of(this);

	/// <summary>Gives the Obj a Wind Zone, a breeze over the whole level, unless it has one, and returns it.</summary>
	public WindZone AddWindZone()
	{
		NativeComponent.Set(NativeWhole.WindZone, this, NativeComponent.Add, Vector4.Zero);
		return new WindZone(this);
	}

	/// <summary>The Obj's Ocean, the sea; null when it has none.</summary>
	public Ocean? Ocean => Ocean.Of(this);

	/// <summary>Gives the Obj an Ocean, a sea at its height in Normal weather, unless it has one, and returns it.</summary>
	public Ocean AddOcean()
	{
		NativeComponent.Set(NativeWhole.Ocean, this, NativeComponent.Add, Vector4.Zero);
		return new Ocean(this);
	}

	/// <summary>The Obj's Pool of water or lava; null when it has none.</summary>
	public Pool? Pool => Pool.Of(this);

	/// <summary>Gives the Obj a Pool, a lake 10 metres across and 4 deep, unless it has one, and returns it.</summary>
	public Pool AddPool()
	{
		NativeComponent.Set(NativeWhole.Pool, this, NativeComponent.Add, Vector4.Zero);
		return new Pool(this);
	}

	/// <summary>The Obj's Stream, water or lava running along its Path; null when it has none.</summary>
	public WaterStream? Stream => WaterStream.Of(this);

	/// <summary>Gives the Obj a Stream, which runs along its Path, unless it has one, and returns it.</summary>
	public WaterStream AddStream()
	{
		NativeComponent.Set(NativeWhole.Stream, this, NativeComponent.Add, Vector4.Zero);
		return new WaterStream(this);
	}

	/// <summary>
	/// The Obj's Reverb Probe, a box of probes baked for how long sound rings through it. Not valid when it has none.
	/// </summary>
	public ReverbProbe ReverbProbe => new ReverbProbe(this);

	/// <summary>Gives the Obj a Reverb Probe, unless it has one, and returns it.</summary>
	public ReverbProbe AddReverbProbe()
	{
		NativeComponent.Set(NativeComponent.ReverbProbe, this, NativeComponent.Add, Vector4.Zero);
		return new ReverbProbe(this);
	}
	/// <summary>The Obj's Lightmap, which keeps it still for lighting, so a bake gives it a lightmap. Not valid when it has none.</summary>
	public Lightmap Lightmap => new Lightmap(this);

	/// <summary>Gives the Obj a Lightmap, unless it has one, and returns it.</summary>
	public Lightmap AddLightmap()
	{
		NativeComponent.Set(NativeComponent.Lightmap, this, NativeComponent.Add, Vector4.Zero);
		return new Lightmap(this);
	}

	/// <summary>The Obj's Light Probe Group, the light probes a bake bakes. Not valid when it has none.</summary>
	public LightProbeGroup LightProbeGroup => new LightProbeGroup(this);

	/// <summary>Gives the Obj a Light Probe Group, filling its box every 2 metres, unless it has one, and returns it.</summary>
	public LightProbeGroup AddLightProbeGroup()
	{
		NativeComponent.Set(NativeComponent.LightProbeGroup, this, NativeComponent.Add, Vector4.Zero);
		return new LightProbeGroup(this);
	}

	/// <summary>The Obj's Heat Body, which takes the temperature of where it is. Not valid when it has none.</summary>
	public HeatBody HeatBody => new HeatBody(this);

	/// <summary>Gives the Obj a Heat Body, unless it has one, and returns it.</summary>
	public HeatBody AddHeatBody()
	{
		NativeComponent.Set(NativeComponent.HeatBody, this, NativeComponent.Add, Vector4.Zero);
		return new HeatBody(this);
	}

	/// <summary>The Obj's Heat Source, which warms or cools what is near it. Not valid when it has none.</summary>
	public HeatSource HeatSource => new HeatSource(this);

	/// <summary>Gives the Obj a Heat Source, unless it has one, and returns it.</summary>
	public HeatSource AddHeatSource()
	{
		NativeComponent.Set(NativeComponent.HeatSource, this, NativeComponent.Add, Vector4.Zero);
		return new HeatSource(this);
	}

	/// <summary>The Obj's Heat Zone, an area hotter or colder than round it. Not valid when it has none.</summary>
	public HeatZone HeatZone => new HeatZone(this);

	/// <summary>Gives the Obj a Heat Zone, unless it has one, and returns it.</summary>
	public HeatZone AddHeatZone()
	{
		NativeComponent.Set(NativeComponent.HeatZone, this, NativeComponent.Add, Vector4.Zero);
		return new HeatZone(this);
	}

	/// <summary>The Obj's Mist. Not valid when it has none.</summary>
	public Mist Mist => new Mist(this);

	/// <summary>Gives the Obj a Mist with the usual settings, emitting, unless it has one, and returns it.</summary>
	public Mist AddMist()
	{
		NativeMist.Set(this, NativeMist.Add, Vector4.Zero);
		return new Mist(this);
	}

	/// <summary>The Obj's Motion Matcher, which animates its model. Not valid when it has none.</summary>
	public MotionMatcher MotionMatcher => new MotionMatcher(this);

	/// <summary>Gives the Obj a Motion Matcher with the usual settings, unless it has one, and returns it.</summary>
	public MotionMatcher AddMotionMatcher()
	{
		NativeMotionMatcher.Set(this, NativeMotionMatcher.Add, Vector4.Zero);
		return new MotionMatcher(this);
	}

	/// <summary>The Obj's Bone Attachment, keeping it on a bone of its parent's model. Not valid without one.</summary>
	public BoneAttachment BoneAttachment => new BoneAttachment(this);

	/// <summary>Gives the Obj a Bone Attachment, unless it has one, and returns it; its bone is set in the Inspector.</summary>
	public BoneAttachment AddBoneAttachment()
	{
		NativeBoneAttachment.Set(this, NativeBoneAttachment.Add, Vector4.Zero);
		return new BoneAttachment(this);
	}

	/// <summary>The Obj's Mob Motion, which animates its model from how it moves. Not valid when it has none.</summary>
	public MobMotion MobMotion => new MobMotion(this);

	/// <summary>Gives the Obj a Mob Motion with the usual settings, unless it has one, and returns it.</summary>
	public MobMotion AddMobMotion()
	{
		NativeMobMotion.Set(this, NativeMobMotion.Add, Vector4.Zero);
		return new MobMotion(this);
	}

	/// <summary>The Obj's Nav Agent, which finds its way to where it is sent and walks it. Not valid when it has none.</summary>
	public NavAgent NavAgent => new NavAgent(this);

	/// <summary>Gives the Obj a Nav Agent, unless it has one, and returns it.</summary>
	public NavAgent AddNavAgent()
	{
		NativeComponent.Set(NativeComponent.NavAgent, this, NativeComponent.Add, Vector4.Zero);
		return new NavAgent(this);
	}

	/// <summary>The Obj's Nav Obstacle, a box agents go round. Not valid when it has none.</summary>
	public NavObstacle NavObstacle => new NavObstacle(this);

	/// <summary>Gives the Obj a Nav Obstacle a metre a side that carves where it stands still, unless it has one, and returns it.</summary>
	public NavObstacle AddNavObstacle()
	{
		NativeComponent.Set(NativeComponent.NavObstacle, this, NativeComponent.Add, Vector4.Zero);
		return new NavObstacle(this);
	}

	/// <summary>The Obj's Crowd Member, its own place in a crowd. Not valid when it has none.</summary>
	public CrowdMember CrowdMember => new CrowdMember(this);

	/// <summary>Gives the Obj a Crowd Member, its tier by its distance, unless it has one, and returns it.</summary>
	public CrowdMember AddCrowdMember()
	{
		NativeComponent.Set(NativeComponent.CrowdMember, this, NativeComponent.Add, Vector4.Zero);
		return new CrowdMember(this);
	}

	/// <summary>The Obj's Block Mob, which walks it through a Block World. Not valid when it has none.</summary>
	public BlockMob BlockMob => new BlockMob(this);

	/// <summary>
	/// Gives the Obj a Block Mob with the usual settings, unless it has one, and the Character Controller it walks
	/// with where it has none, and returns it.
	/// </summary>
	public BlockMob AddBlockMob()
	{
		NativeBlockMob.Set(this, NativeBlockMob.Add, Vector4.Zero);
		return new BlockMob(this);
	}

	/// <summary>The Obj's Character Controller, which walks it. Not valid when it has none.</summary>
	public CharacterController CharacterController => new CharacterController(this);

	/// <summary>Gives the Obj a Character Controller, unless it has one, and returns it.</summary>
	public CharacterController AddCharacterController()
	{
		NativePhysics.Set(this, NativePhysics.CharacterAdd, Vector4.Zero);
		return new CharacterController(this);
	}

	/// <summary>
	/// The Obj's layer, by number from 0 to 31, as Unity's GameObject.layer: what physics keeps apart and asks after.
	/// LayerMask.NameToLayer finds one by the name the project gives it.
	/// </summary>
	public int Layer
	{
		get { return NativeLayers.Of(this); }
		set { NativeLayers.Set(this, value); }
	}

	/// <summary>
	/// Whether the Obj is drawn. False hides its meshes and models, and those of every Obj under it, as a wizard
	/// turned to mist is; its lights, effects, colliders and scripts carry on.
	/// </summary>
	public bool Visible
	{
		get { return NativeLayers.Visible(this); }
		set { NativeLayers.SetVisible(this, value); }
	}

	/// <summary>The Obj's Joint, which holds its Rigidbody to another or to the world. Not valid when it has none.</summary>
	public Joint Joint => new Joint(this);

	/// <summary>Gives the Obj a Joint of a type, unless it has one, held to a Rigidbody, or to the world for none.</summary>
	public Joint AddJoint(JointType type = JointType.Fixed, Rigidbody connectedBody = default)
	{
		NativePhysics.Set(this, NativePhysics.JointAdd, new Vector4((int)type, 0f, 0f, 0f));
		var joint = new Joint(this);
		if (connectedBody.Obj.IsValid)
		{
			joint.ConnectedBody = connectedBody;
		}
		return joint;
	}

	/// <summary>The Obj's Collider2D, its flat shape for 2D physics. Not valid when it has none.</summary>
	public Collider2D Collider2D => new Collider2D(this);

	/// <summary>Gives the Obj a Collider2D of a shape, unless it has one, and returns it.</summary>
	public Collider2D AddCollider2D(ColliderShape2D shape = ColliderShape2D.Box)
	{
		NativePhysics.Set(this, NativePhysics.Collider2DAdd, new Vector4((int)shape, 0f, 0f, 0f));
		return new Collider2D(this);
	}

	/// <summary>The Obj's Rigidbody2D, which hands it to 2D physics. Not valid when it has none.</summary>
	public Rigidbody2D Rigidbody2D => new Rigidbody2D(this);

	/// <summary>Gives the Obj a Rigidbody2D, unless it has one, and returns it. It needs a Collider2D too, for a shape.</summary>
	public Rigidbody2D AddRigidbody2D()
	{
		NativePhysics.Set(this, NativePhysics.Body2DAdd, Vector4.Zero);
		return new Rigidbody2D(this);
	}

	/// <summary>The Obj's Vehicle, which drives its Rigidbody on its children's Wheels. Not valid when it has none.</summary>
	public Vehicle Vehicle => new Vehicle(this);

	/// <summary>Gives the Obj a Vehicle of a kind, unless it has one, and returns it. It needs a Collider and a Rigidbody too.</summary>
	public Vehicle AddVehicle(VehicleKind kind = VehicleKind.Car)
	{
		NativePhysics.Set(this, NativePhysics.VehicleAdd, new Vector4((int)kind, 0f, 0f, 0f));
		return new Vehicle(this);
	}

	/// <summary>The Obj's Wheel, as one of its parent's Vehicle's wheels. Not valid when it has none.</summary>
	public Wheel Wheel => new Wheel(this);

	/// <summary>Gives the Obj a Wheel, unless it has one, and returns it. Its parent's Vehicle drives on it.</summary>
	public Wheel AddWheel()
	{
		NativePhysics.Set(this, NativePhysics.WheelAdd, Vector4.Zero);
		return new Wheel(this);
	}

	/// <summary>The Obj's Audio Source, which plays a sound from it. Not valid when it has none.</summary>
	public AudioSource AudioSource => new AudioSource(this);

	/// <summary>
	/// Gives the Obj an Audio Source, unless it has one, and returns it: in 3D, playing the sound given, or none
	/// until one is set. Call Play on it to hear it.
	/// </summary>
	public AudioSource AddAudioSource(Sound sound = default)
	{
		NativeAudio.SetSource(this, NativeAudio.SourceAdd, 1f);
		var source = new AudioSource(this);
		if (sound.IsValid)
		{
			source.Sound = sound;
		}
		return source;
	}

	public static bool operator ==(Obj left, Obj right)
	{
		return left.Id == right.Id;
	}

	public static bool operator !=(Obj left, Obj right)
	{
		return left.Id != right.Id;
	}

	public bool Equals(Obj other)
	{
		return Id == other.Id;
	}

	public override bool Equals(object? other)
	{
		return other is Obj obj && Equals(obj);
	}

	public override int GetHashCode()
	{
		return Id.GetHashCode();
	}

	public override string ToString()
	{
		return IsValid ? $"Obj({Name})" : "Obj(None)";
	}

	private static unsafe Obj Copy(Obj original, Transform? placement, bool worldSpace, Obj parent)
	{
		if (!original.IsValid)
		{
			Log.Error("Instantiate was given an Obj that is gone.");
			return None;
		}

		var value = placement.GetValueOrDefault();
		var copy = Native.Copy(original, placement.HasValue ? &value : null, worldSpace, parent, out var handles);
		Activation.Run(handles);
		return copy;
	}

	private static Transform PlacedAt(Vector3 position, Quaternion rotation)
	{
		return Transform.Identity with { Position = position, Rotation = rotation };
	}
}
