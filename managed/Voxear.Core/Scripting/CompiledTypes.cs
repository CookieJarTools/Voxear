using System.ComponentModel;
using System.Diagnostics.CodeAnalysis;

namespace Voxear.Scripting;

/// <summary>
/// Tells the native compiler of a generic type the scripts' fields hold, such as List&lt;float&gt;, so a game compiled to
/// native code can make and fill it by reflection as scenes and saves do. Code Voxear.Analyzers writes into the scripts
/// names each one; scripts run as assemblies need none of it.
/// </summary>
[EditorBrowsable(EditorBrowsableState.Never)]
public static class CompiledTypes
{
	private const DynamicallyAccessedMemberTypes Filled = DynamicallyAccessedMemberTypes.PublicConstructors
		| DynamicallyAccessedMemberTypes.NonPublicConstructors
		| DynamicallyAccessedMemberTypes.PublicMethods
		| DynamicallyAccessedMemberTypes.PublicProperties
		| DynamicallyAccessedMemberTypes.Interfaces;

	/// <summary>Keeps what reflection makes and fills a value of T with; the scripts' generated code calls it.</summary>
	public static void Keep<[DynamicallyAccessedMembers(Filled)] T>()
	{
	}
}
