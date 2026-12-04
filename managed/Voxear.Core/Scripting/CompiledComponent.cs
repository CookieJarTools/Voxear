using System;
using System.Collections.Generic;
using Voxear.Saving;

namespace Voxear.Scripting;

/// <summary>The methods made for one component struct: every value of it to save, putting a saved one back, and adding a boxed one.</summary>
internal sealed record CompiledComponent(Func<List<SaveNode>> Capture, Action<Entity, SaveNode> Put, Action<Entity, object> Add);
