namespace Voxear;

/// <summary>What the maps show of the world.</summary>
public enum MapShows
{
	/// <summary>All of it, known or not.</summary>
	Everything = 0,

	/// <summary>What was seen from where the maps follow, as it goes.</summary>
	Explored = 1,

	/// <summary>Only what scripts reveal, with MapKnowledge.</summary>
	GameDecides = 2,

	/// <summary>What was seen, as it was when last seen: ground dug or built out of sight changes on the map once
	/// it is seen again.</summary>
	ExploredAsLastSeen = 3,
}
