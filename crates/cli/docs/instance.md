# Instances, services, attributes, tags, and tweens

`Instance.new(class, parent?)` knows every Roblox class that can be created. A typo in a class, property, or enum name gives an
error with a suggestion. Being creatable does not mean being drawn: see the topic `limits`.

- Tree: `Parent Name ClassName`, `:FindFirstChild(name, recursive?) :WaitForChild :FindFirstChildOfClass
  :FindFirstChildWhichIsA :FindFirstAncestor :FindFirstAncestorOfClass :FindFirstAncestorWhichIsA :GetChildren
  :GetDescendants :IsA :IsDescendantOf :IsAncestorOf :GetFullName :Clone :Destroy :ClearAllChildren`.
- Attributes: `:SetAttribute :GetAttribute :GetAttributes :GetAttributeChangedSignal`.
- Tags: `:AddTag :RemoveTag :HasTag :GetTags`, and `CollectionService` (`:GetTagged :GetInstanceAddedSignal ...`).
- Events: `Changed ChildAdded ChildRemoved DescendantAdded DescendantRemoving AncestryChanged AttributeChanged Destroying`,
  `:GetPropertyChangedSignal(name)`.
- `BindableEvent` (`:Fire`, `.Event`) and `BindableFunction` (`:Invoke`, `.OnInvoke`).

Only the contents of `workspace` are drawn in 3D space. Keep spares in `ReplicatedStorage` or `ServerStorage`.

Services that work: `Workspace Lighting RunService TweenService CollectionService Debris SoundService StarterGui
ReplicatedStorage ServerStorage KeyframeSequenceProvider ContentProvider Players`. `Players` is always empty: build your own
characters in `workspace`. Player input (`UserInputService`, `Touched`, clicks) never fires.

## Tweens
```luau
Stage.Duration = 2
local TweenService = game:GetService("TweenService")

local box = Instance.new("Part")
box.Anchored = true
box.Position = Vector3.new(-4, 1, 0)
box.Parent = workspace

local info = TweenInfo.new(0.8, Enum.EasingStyle.Quint, Enum.EasingDirection.Out, 0, false, 0.1)
local tween = TweenService:Create(box, info, {
	Position = Vector3.new(4, 1, 0),
	Color = Color3.fromRGB(255, 120, 40),
})
tween:Play()
tween.Completed:Connect(function(state) end)
```

`:Play :Pause :Cancel`, `PlaybackState`, `Completed`. A new tween on the same property cancels the old one.
`TweenService:GetValue(alpha, style, direction)` gives an easing value. For many keyframes use `Timeline` (topic `animation`).
