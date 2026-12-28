# Physics for falling, stacking, and bouncing objects

Parts without `Anchored` that are not connected by a `Motor6D` and are not characters are simulated as rigid bodies: they fall,
collide, stack, roll, and bounce. Parts joined by a `Weld` or `WeldConstraint` move as one object.

- Mass, friction, and bounce follow `Material` and size: `Metal` is heavy, `Ice` is slippery, `Rubber` bounces.
- `AssemblyLinearVelocity` and `AssemblyAngularVelocity` can be read and set. `:ApplyImpulse(v)`, `:ApplyAngularImpulse(v)`,
  `.Mass`, `:GetMass()`. Mass is computed per part and does not include parts welded to it.
- `workspace.Gravity` defaults to 196.2.
- A velocity on an `Anchored` part works like a conveyor belt.
- `CanCollide = false` passes through. Parts whose `CFrame` is set every frame (tween, Timeline) are not pulled by gravity, but
  still push other objects.
- A `MeshPart` collides as a box the size of `Size`. For hollow shapes, combine several invisible parts.

Not available yet: hinges, springs, ropes, `AlignPosition`, `LinearVelocity`, `BodyVelocity` and their relatives (they give a
warning), `Touched`, `workspace:Raycast`, collision groups, `CustomPhysicalProperties`.

```luau
Stage.Duration = 1.5

local floor = Instance.new("Part")
floor.Anchored, floor.Size = true, Vector3.new(40, 1, 40)
floor.Position = Vector3.new(0, -0.5, 0)
floor.Parent = workspace

for i = 1, 5 do
	local box = Instance.new("Part")
	box.Size, box.Material = Vector3.one * 2, Enum.Material.Wood
	box.Position = Vector3.new(0, 2 * i - 1, 0) -- start exactly touching, not overlapping
	box.Parent = workspace
end

local ball = Instance.new("Part")
ball.Shape, ball.Size = Enum.PartType.Ball, Vector3.one * 3
ball.Material, ball.Position = Enum.Material.Metal, Vector3.new(-14, 4, 0)
ball.Parent = workspace
ball.AssemblyLinearVelocity = Vector3.new(45, 8, 0)
```

Objects that must land in an exact place are easier to control with `Timeline` than with physics.
