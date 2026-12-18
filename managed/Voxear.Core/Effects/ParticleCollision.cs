namespace Voxear;

/// <summary>What a Particle System's particles meet on their way.</summary>
public enum ParticleCollision
{
	/// <summary>Nothing: they pass through everything.</summary>
	Off,

	/// <summary>
	/// What the main view sees, by its depth: the cheapest, and right for sparks, rain and debris in front of the
	/// player. What is out of view or hidden behind something stops nothing.
	/// </summary>
	Depth,

	/// <summary>
	/// The ground and the colliders on it, in view or not: heightmap Terrains, the blocks of a world of blocks round
	/// the camera, and the nearest Box, Sphere and Capsule colliders. For what falls behind the player.
	/// </summary>
	Ground,

	/// <summary>
	/// Everything drawn, in view or not, meshes too, by a ray along each particle's way each frame. The dearest:
	/// 65,536 particles a frame among every system that uses it.
	/// </summary>
	Rays,
}
