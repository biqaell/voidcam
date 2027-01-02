-- The part of the API that is more natural to write in Luau: anything that waits (yields) and thin
-- wrappers. Returns (methods per class, helper functions for Rust).
local R = ...

local rawpcall, rawxpcall, yield, running = pcall, xpcall, coroutine.yield, coroutine.running
local trace, unpackAll = debug.traceback, table.unpack

---------------------------------------------------------------- errors

local function fix(e)
	return R.fixError(e, trace())
end

function pcall(f, ...)
	return rawxpcall(f, fix, ...)
end

function xpcall(f, handler, ...)
	return rawxpcall(f, function(e)
		return handler(fix(e))
	end, ...)
end

local rawresume = coroutine.resume
local function resumed(co, ok, ...)
	if not ok then
		return false, R.fixError((...), trace(co))
	end
	return ok, ...
end
coroutine.resume = function(co, ...)
	return resumed(co, rawresume(co, ...))
end

---------------------------------------------------------------- output and time

local function join(...)
	local parts = table.pack(...)
	for i = 1, parts.n do
		parts[i] = tostring(parts[i])
	end
	return table.concat(parts, " ")
end

function print(...)
	R.print(join(...))
end

function warn(...)
	R.print("[warning] " .. join(...))
end

local now = R.time
time = now
elapsedTime = now
ElapsedTime = now
function tick()
	return R.epoch + now()
end

local realTime, realDate = os.time, os.date
os.clock = now
os.time = function(parts)
	return if parts then realTime(parts) else math.floor(R.epoch + now())
end
os.date = function(format, at)
	-- Always UTC: the computer's time zone must not change the content of the video.
	format = string.gsub(format or "%c", "^!", "")
	return realDate("!" .. format, at or R.epoch + now())
end

math.randomseed(20240101)
loadstring = nil

---------------------------------------------------------------- task

local function threadOf(f, what)
	if type(f) == "thread" then
		return f
	elseif type(f) == "function" then
		return coroutine.create(f)
	end
	error(what .. " needs a function or thread, got " .. typeof(f))
end

task = {}

function task.wait(seconds)
	R.timer(running(), seconds or 0, false)
	return yield()
end

function task.spawn(f, ...)
	local co = threadOf(f, "task.spawn")
	R.resume(co, ...)
	return co
end

function task.defer(f, ...)
	local co = threadOf(f, "task.defer")
	R.defer(co, ...)
	return co
end

function task.delay(seconds, f, ...)
	local co = threadOf(f, "task.delay")
	R.timer(co, seconds or 0, true, ...)
	return co
end

function task.cancel(co)
	if type(co) ~= "thread" then
		error("task.cancel needs a thread, got " .. typeof(co))
	end
	local status = coroutine.status(co)
	if status == "suspended" then
		coroutine.close(co)
	elseif status ~= "dead" then
		error("task.cancel: a running thread cannot be cancelled")
	end
end

function task.synchronize() end
function task.desynchronize() end

function wait(seconds)
	return task.wait(seconds), now()
end

function spawn(f)
	task.defer(f)
end

function delay(seconds, f)
	task.delay(seconds, f)
end

---------------------------------------------------------------- Vector3

local create, magnitude, normalize, dot = vector.create, vector.magnitude, vector.normalize, vector.dot

local function component(v)
	return v or 0
end

Vector3 = {
	new = function(x, y, z)
		return create(component(x), component(y), component(z))
	end,
	zero = create(0, 0, 0),
	one = create(1, 1, 1),
	xAxis = create(1, 0, 0),
	yAxis = create(0, 1, 0),
	zAxis = create(0, 0, 1),
}

local normals = {
	Right = create(1, 0, 0),
	Top = create(0, 1, 0),
	Back = create(0, 0, 1),
	Left = create(-1, 0, 0),
	Bottom = create(0, -1, 0),
	Front = create(0, 0, -1),
}
function Vector3.fromNormalId(id)
	return normals[id.Name]
end
Vector3.FromNormalId = Vector3.fromNormalId
function Vector3.fromAxis(axis)
	return if axis.Name == "X" then Vector3.xAxis elseif axis.Name == "Y" then Vector3.yAxis else Vector3.zAxis
end
Vector3.FromAxis = Vector3.fromAxis

local V = {
	Dot = dot,
	Cross = vector.cross,
	Abs = vector.abs,
	Ceil = vector.ceil,
	Floor = vector.floor,
	Sign = vector.sign,
	Max = vector.max,
	Min = vector.min,
}
function V.Lerp(a, b, k)
	return a + (b - a) * k
end
function V.FuzzyEq(a, b, epsilon)
	return magnitude(a - b) <= (epsilon or 1e-5) * math.max(1, magnitude(a))
end
function V.Angle(a, b, axis)
	return vector.angle(a, b, axis)
end

local getters = {
	Magnitude = magnitude,
	magnitude = magnitude,
	Unit = normalize,
	unit = normalize,
}
-- The VM itself answers `v.X`; this is for names only known at run time, `v[axis]`.
for _, axis in { "x", "y", "z" } do
	local function get(v)
		return if axis == "x" then v.x elseif axis == "y" then v.y else v.z
	end
	getters[axis], getters[string.upper(axis)] = get, get
end

local vectorMeta = {
	__metatable = "locked",
	__type = "Vector3",
	__index = function(v, key)
		local get = getters[key]
		if get then
			return get(v)
		end
		local method = V[key]
		if method then
			return method
		end
		error(`'{key}' is not a member of Vector3`)
	end,
	__tostring = function(v)
		return `{v.x}, {v.y}, {v.z}`
	end,
}

---------------------------------------------------------------- types that do not exist yet

local function unsupported(name, instead)
	return setmetatable({}, {
		__index = function()
			error(`{name} is not supported yet: {instead}`)
		end,
	})
end
local measure = "compute the position from CFrame and Size"
PhysicalProperties = unsupported("PhysicalProperties", "mass and friction follow Material")
Ray = unsupported("Ray", measure)

---------------------------------------------------------------- require

local modules = {}

local function makeRequire(folder)
	return function(target)
		local key = R.moduleKey(folder, target)
		local m = key and modules[key]
		if m then
			while m.loading do
				if m.thread == running() then
					error(`require melingkar: {m.name} sedang dimuat`)
				end
				task.wait()
			end
			if m.failed then
				error(m.failed, 0)
			end
			return m.value
		end
		local id, name, f = R.findModule(folder, target)
		m = { loading = true, name = name, thread = running() }
		modules[id] = m
		local result = table.pack(pcall(f))
		m.loading = false
		if not result[1] then
			m.failed = result[2]
		elseif result.n ~= 2 then
			m.failed = `Module {name} must return exactly one value`
		end
		if m.failed then
			error(m.failed, 0)
		end
		m.value = result[2]
		return m.value
	end
end

---------------------------------------------------------------- methods per class

local M = {}

M.Instance = {
	FindFirstChild = R.find,
	FindFirstChildOfClass = R.findClass,
	FindFirstChildWhichIsA = R.findIsA,
	FindFirstAncestor = R.ancestor,
	FindFirstAncestorOfClass = R.ancestorClass,
	FindFirstAncestorWhichIsA = R.ancestorIsA,
	GetChildren = R.children,
	children = R.children,
	GetDescendants = R.descendants,
	IsA = R.isA,
	isA = R.isA,
	IsDescendantOf = R.isDescendantOf,
	GetFullName = R.fullName,
	Clone = R.clone,
	clone = R.clone,
	Destroy = R.destroy,
	destroy = R.destroy,
	Remove = R.destroy,
	ClearAllChildren = R.clear,
	SetAttribute = R.setAttribute,
	GetAttribute = R.getAttribute,
	GetAttributes = R.getAttributes,
	GetPropertyChangedSignal = R.propSignal,
	GetTags = R.getTags,
}
local Instances = M.Instance

function Instances:IsAncestorOf(other)
	return R.isDescendantOf(other, self)
end

function Instances:GetAttributeChangedSignal(name)
	return R.signal(self, "attr:" .. name)
end

function Instances:AddTag(tag)
	R.setTag(self, tag, true)
end

function Instances:RemoveTag(tag)
	R.setTag(self, tag, false)
end

function Instances:HasTag(tag)
	return table.find(R.getTags(self), tag) ~= nil
end

function Instances:WaitForChild(name, timeout)
	local start, warned = now(), false
	while true do
		local found = R.find(self, name)
		if found then
			return found
		end
		local waited = now() - start
		if timeout and waited >= timeout then
			return nil
		end
		if not timeout and not warned and waited > 5 then
			warned = true
			warn(`{self:GetFullName()}:WaitForChild("{name}") has been waiting for more than 5 seconds; the name may be wrong`)
		end
		task.wait()
	end
end

M.PVInstance = {
	GetPivot = R.getPivot,
	PivotTo = R.pivotTo,
}

M.BasePart = {}
function M.BasePart:ApplyImpulse(impulse)
	R.impulse(self, impulse, false)
end
function M.BasePart:ApplyAngularImpulse(impulse)
	R.impulse(self, impulse, true)
end
function M.BasePart:GetMass()
	return self.Mass
end
-- Network ownership means nothing without players.
function M.BasePart:SetNetworkOwner() end

M.Model = {
	GetScale = function(self)
		return R.rawGet(self, "Scale") or 1
	end,
	ScaleTo = R.scaleTo,
	GetBoundingBox = R.bounds,
	SetPrimaryPartCFrame = R.pivotTo,
	GetPrimaryPartCFrame = R.getPivot,
}
function M.Model:GetExtentsSize()
	local _, size = R.bounds(self)
	return size
end
function M.Model:MoveTo(position)
	local pivot = R.getPivot(self)
	R.pivotTo(self, pivot.Rotation + position)
end
function M.Model:TranslateBy(offset)
	R.pivotTo(self, R.getPivot(self) + offset)
end

M.Camera = {
	WorldToViewportPoint = R.toScreen,
	WorldToScreenPoint = R.toScreen,
}
function M.Camera:GetRenderCFrame()
	return self.CFrame
end
function M.Camera:ViewportPointToRay(x, y, depth)
	local c = R.fromScreen(self, x, y)
	return { Origin = c.Position + c.LookVector * (depth or 0), Direction = c.LookVector }
end
M.Camera.ScreenPointToRay = M.Camera.ViewportPointToRay

M.DataModel = {}
function M.DataModel:GetService(name)
	return R.service(name)
end
M.DataModel.getService = M.DataModel.GetService
function M.DataModel:FindService(name)
	return R.findService(name)
end
function M.DataModel:IsLoaded()
	return true
end
function M.DataModel:BindToClose() end

M.Workspace = {
	Raycast = R.raycast,
	Blockcast = R.blockcast,
	Spherecast = R.spherecast,
	Shapecast = R.shapecast,
	GetPartBoundsInBox = R.boundsInBox,
	GetPartBoundsInRadius = R.boundsInRadius,
	GetPartsInPart = R.partsInPart,
}
function M.Workspace:GetServerTimeNow()
	return R.epoch + now()
end

M.RunService = {
	BindToRenderStep = R.bind,
	UnbindFromRenderStep = R.unbind,
}
for name, value in { IsStudio = true, IsRunning = true, IsRunMode = true, IsClient = true, IsServer = true, IsEdit = false } do
	M.RunService[name] = function()
		return value
	end
end

M.TweenService = {}
function M.TweenService:Create(instance, info, goals)
	return R.tween(instance, info, goals)
end
function M.TweenService:GetValue(alpha, style, direction)
	return R.easeValue(alpha, style, direction)
end
M.TweenBase = { Play = R.tweenPlay, Pause = R.tweenPause, Cancel = R.tweenCancel }

M.Debris = {}
function M.Debris:AddItem(item, seconds)
	R.debris(item, seconds or 10)
end

M.ContentProvider = {}
function M.ContentProvider:PreloadAsync(list, callback)
	-- Assets are loaded when their property is set, so there is nothing to wait for.
	if callback then
		for _, item in list do
			callback(if typeof(item) == "Instance" then item:GetFullName() else item, Enum.AssetFetchStatus.Success)
		end
	end
end
function M.ContentProvider:Preload() end

M.CollectionService = {}
function M.CollectionService:AddTag(instance, tag)
	R.setTag(instance, tag, true)
end
function M.CollectionService:RemoveTag(instance, tag)
	R.setTag(instance, tag, false)
end
function M.CollectionService:HasTag(instance, tag)
	return instance:HasTag(tag)
end
function M.CollectionService:GetTags(instance)
	return R.getTags(instance)
end
function M.CollectionService:GetTagged(tag)
	return R.tagged(tag)
end
function M.CollectionService:GetInstanceAddedSignal(tag)
	return R.signal(self, "tag-added:" .. tag)
end
function M.CollectionService:GetInstanceRemovedSignal(tag)
	return R.signal(self, "tag-removed:" .. tag)
end

M.Lighting = {}
function M.Lighting:GetMinutesAfterMidnight()
	return self.ClockTime * 60
end
function M.Lighting:SetMinutesAfterMidnight(minutes)
	self.ClockTime = minutes / 60 % 24
end

M.SoundService = {}
function M.SoundService:PlayLocalSound(sound)
	R.soundPlay(sound)
end
M.Sound = {
	Play = R.soundPlay,
	play = R.soundPlay,
	Stop = R.soundStop,
	stop = R.soundStop,
	Pause = R.soundPause,
	Resume = R.soundResume,
}

M.ParticleEmitter = {}
function M.ParticleEmitter:Emit(count)
	count = math.floor(count or 16)
	if count > 0 then
		R.rawSet(self, "_Emit", (R.rawGet(self, "_Emit") or 0) + count)
	end
end
function M.ParticleEmitter:Clear()
	R.rawSet(self, "_Clear", true)
	R.rawSet(self, "_Emit", 0)
end
M.Trail = {}
function M.Trail:Clear()
	R.rawSet(self, "_Clear", true)
end

local loaders = { LoadAnimation = R.loadTrack, GetPlayingAnimationTracks = R.playingTracks }
M.Animator = loaders
M.AnimationController = {
	LoadAnimation = R.loadTrack,
	GetPlayingAnimationTracks = function(self)
		local animator = self:FindFirstChildOfClass("Animator")
		return if animator then R.playingTracks(animator) else {}
	end,
}
M.Humanoid = M.AnimationController

M.AnimationTrack = {
	Play = R.trackPlay,
	Stop = R.trackStop,
	AdjustSpeed = R.trackSpeed,
	AdjustWeight = R.trackWeight,
}
function M.AnimationTrack:GetMarkerReachedSignal(name)
	return R.signal(self, "marker:" .. name)
end

M.BindableEvent = {}
function M.BindableEvent:Fire(...)
	R.fire(self, "Event", ...)
end

local invokes = {}
M.BindableFunction = {}
function M.BindableFunction:Invoke(...)
	local f = invokes[self]
	if not f then
		error(`{self:GetFullName()}: OnInvoke is not set`)
	end
	return f(...)
end

-- A Pose's easing applies until the next pose. Clips only know straight lines, so the others are
-- sampled densely.
local function eased(joint)
	local times, frames = {}, {}
	for i, t in joint[2] do
		local from, to, style = joint[3][i], joint[3][i + 1], joint.easing[i][1]
		table.insert(times, t)
		table.insert(frames, from)
		local span = if to then joint[2][i + 1] - t else 0
		if style == "Constant" and span > 1e-4 then
			table.insert(times, t + span - 1e-4)
			table.insert(frames, from)
		elseif style ~= "Linear" and style ~= "Constant" and span > 0 then
			local count = math.clamp(math.ceil(span * 60), 1, 3600)
			for n = 1, count - 1 do
				table.insert(times, t + span * n / count)
				table.insert(frames, from:Lerp(to, R.ease(style, joint.easing[i][2], n / count)))
			end
		end
	end
	return { joint[1], times, frames }
end

-- A KeyframeSequence made by a script becomes a clip that Animation.AnimationId can use.
M.KeyframeSequenceProvider = {}
function M.KeyframeSequenceProvider:RegisterKeyframeSequence(sequence)
	local joints, order, markers, length = {}, {}, {}, 0
	local frames = {}
	for _, k in sequence:GetChildren() do
		if k:IsA("Keyframe") then
			table.insert(frames, k)
		end
	end
	if #frames == 0 then
		error("The KeyframeSequence contains no Keyframe")
	end
	table.sort(frames, function(a, b)
		return a.Time < b.Time
	end)
	for _, k in frames do
		length = math.max(length, k.Time)
		for _, d in k:GetDescendants() do
			if d:IsA("Pose") and d.Weight > 0 then
				local joint = joints[d.Name]
				if not joint then
					joint = { d.Name, {}, {}, easing = {} }
					joints[d.Name] = joint
					table.insert(order, joint)
				end
				table.insert(joint[2], k.Time)
				table.insert(joint[3], d.CFrame)
				local style = if d.EasingStyle.Name == "CubicV2" then "Cubic" else d.EasingStyle.Name
				table.insert(joint.easing, { style, d.EasingDirection.Name })
			elseif d:IsA("KeyframeMarker") then
				table.insert(markers, { k.Time, d.Name, d.Value })
			end
		end
	end
	for i, joint in order do
		order[i] = eased(joint)
	end
	return R.clip(sequence.Name, length, order, markers, sequence.Loop, sequence.Priority)
end

---------------------------------------------------------------- Stage

local readers = {
	Duration = R.getDuration,
	Time = now,
	FPS = function()
		return R.fps
	end,
	Size = function()
		return R.size
	end,
}
local stageMethods = {}
local function stageMethod(name, implementation)
    stageMethods[name] = function(self, ...)
        assert(self == Stage, "Call Stage:"..name.." with a colon")
        return implementation(...)
    end
end
local input, queue = R.inputPrelude(R)
M.UserInputService = input
stageMethod("QueueInput", queue)
local players, remote, add, remove, inbound = R.playersPrelude(R)
M.Players, M.RemoteEvent = players, remote
stageMethod("AddTestPlayer", add)
stageMethod("RemoveTestPlayer", remove)
stageMethod("ReceiveTestRemote", inbound)
function stageMethods:Import(path)
	if self ~= Stage then
		error("Call it with a colon: Stage:Import(\"file.glb\")")
	end
	return R.import(path)
end
function stageMethods:Finish()
	R.finish()
end

Stage = setmetatable({}, {
	__index = function(_, key)
		local read = readers[key]
		if read then
			return read()
		end
		return stageMethods[key] or error(`'{key}' is not a member of Stage. Available: Import, Finish, QueueInput, AddTestPlayer, RemoveTestPlayer, ReceiveTestRemote, Duration, FPS, Size, Time`)
	end,
	__newindex = function(_, key, value)
		if key ~= "Duration" then
			error(`Stage.{key} cannot be set; only Stage.Duration can`)
		end
		R.setDuration(value)
	end,
	__tostring = function()
		return "Stage"
	end,
})

R.vectorMeta(vectorMeta)

return M, {
	signalWait = function(signal)
		signal:_wake(running())
		return yield()
	end,
	makeRequire = makeRequire,
	setInvoke = function(instance, f)
		invokes[instance] = f
	end,
}
