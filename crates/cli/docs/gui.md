# 2D text and images on top of the video

A `ScreenGui` in `StarterGui` is drawn after the screen effects. The point (0, 0) is always the top left corner of the video.

- Classes: `Frame TextLabel TextButton TextBox ImageLabel ImageButton CanvasGroup ScrollingFrame BillboardGui`.
- Layout: `UIListLayout UIGridLayout UIFlexItem UIPadding UIScale UIAspectRatioConstraint UISizeConstraint UITextSizeConstraint`.
- Decoration: `UICorner UIStroke UIGradient`. Images: `ScaleType` `Stretch Fit Crop Tile Slice` (`SliceCenter` = `Rect`).
- Text: `Text TextSize TextScaled TextWrapped TextTruncate LineHeight TextXAlignment TextYAlignment TextStrokeTransparency
  MaxVisibleGraphemes RichText` (tags `b i u s br font stroke`).
- The system font most similar to `Font` is used. For your own font: `label:SetAttribute("FontFile", "assets/title.ttf")`.
- To fade a group of elements together, use `CanvasGroup.GroupTransparency`.
- A `BillboardGui` follows an object in the world, but always appears on top of other objects.
- `AbsoluteSize` and `AbsolutePosition` can only be read when there is no layout, padding, or `UIScale`. `TextBounds` cannot.

Sizes that are safe at every resolution: use `Scale`, not `Offset`, and `TextScaled` with a `UITextSizeConstraint`.
The Roblox defaults are 8 for `TextSize` and 1 for `BorderSizePixel`; set them yourself.

```luau
Stage.Duration = 2

local gui = Instance.new("ScreenGui")
gui.ZIndexBehavior = Enum.ZIndexBehavior.Sibling
gui.Parent = game:GetService("StarterGui")

local title = Instance.new("TextLabel")
title.Text = "CHAPTER ONE"
title.Font = Enum.Font.GothamBold
title.TextScaled = true
title.TextColor3 = Color3.new(1, 1, 1)
title.BackgroundTransparency = 1
title.AnchorPoint = Vector2.new(0.5, 0.5)
title.Position = UDim2.fromScale(0.5, 0.82)
title.Size = UDim2.fromScale(0.6, 0.09)
title.Parent = gui

local stroke = Instance.new("UIStroke")
stroke.Thickness = 3
stroke.Parent = title

title.MaxVisibleGraphemes = 0
for i = 1, #title.Text do
	title.MaxVisibleGraphemes = i
	task.wait(0.05)
end
```

Not available yet: `SurfaceGui`, `ViewportFrame`, `VideoFrame`, `UIPageLayout`, `UITableLayout`, color emoji, right-to-left
Arabic and Hebrew text.
