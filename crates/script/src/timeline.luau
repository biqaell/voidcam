-- The `Timeline` global: keyframes for many properties at once, with curves as in Blender. The
-- value at second t is always a pure function of t, so Seek to anywhere gives the same result.
local R = ...

local Timeline = {}
Timeline.__index = Timeline

local BAKE_FPS = 60

local function check(self, name)
	if getmetatable(self) ~= Timeline then
		error(`Call it with a colon: timeline:{name}(...)`)
	end
end

function Timeline.new(options)
	options = options or {}
	local done = Instance.new("BindableEvent")
	return setmetatable({
		Looped = options.Looped or false,
		Speed = options.Speed or 1,
		Length = options.Length or 0,
		Time = 0,
		Playing = false,
		Completed = done.Event,
		_done = done,
		_channels = {},
		_calls = {},
		_markers = {},
		_signals = {},
	}, Timeline)
end

local function channel(self, instance, property)
	if typeof(instance) ~= "Instance" then
		error(`Timeline needs an Instance, got {typeof(instance)}`)
	end
	local list = self._channels
	for _, c in list do
		if c.instance == instance and c.property == property then
			return c
		end
	end
	local _ = instance[property] -- typos surface right here
	local c = { instance = instance, property = property, curve = R.curve() }
	table.insert(list, c)
	return c
end

local function duration(value, what)
	if type(value) ~= "number" or not (value >= 0 and value < math.huge) then
		error(`{what} must be a number of seconds starting at 0`)
	end
	return value
end

-- `easing` shapes the motion from this keyframe to the next. Empty = automatic smoothing.
function Timeline:Key(instance, property, time, value, easing)
	check(self, "Key")
	duration(time, "Keyframe time")
	local c = channel(self, instance, property)
	if c.drive then
		error(`{property} is already driven by Drive`)
	end
	c.curve:Key(time, value, easing)
	self.Length = math.max(self.Length, time)
	return self
end

-- Several keyframes at once: { {time, value, easing}, ... }
function Timeline:Keys(instance, property, list)
	check(self, "Keys")
	for _, k in list do
		self:Key(instance, property, k[1], k[2], k[3])
	end
	return self
end

-- Drive a property with a pure function of time: function(t) return value end
function Timeline:Drive(instance, property, f)
	check(self, "Drive")
	if type(f) ~= "function" then
		error(`Timeline:Drive needs a function, got {typeof(f)}`)
	end
	channel(self, instance, property).drive = f
	return self
end

-- Run a function when the Timeline passes this second (sound, particles, scene changes).
function Timeline:Call(time, f)
	check(self, "Call")
	duration(time, "Call time")
	table.insert(self._calls, { time, f })
	table.sort(self._calls, function(a, b)
		return a[1] < b[1]
	end)
	self.Length = math.max(self.Length, time)
	return self
end

function Timeline:Marker(time, name, value)
	check(self, "Marker")
	duration(time, "Marker time")
	table.insert(self._markers, { time, name, value or "" })
	return self:Call(time, function()
		local signal = self._signals[name]
		if signal then
			signal:Fire(value or "")
		end
	end)
end

function Timeline:GetMarkerReachedSignal(name)
	check(self, "GetMarkerReachedSignal")
	if not self._signals[name] then
		self._signals[name] = Instance.new("BindableEvent")
	end
	return self._signals[name].Event
end

local function valueAt(c, t)
	if c.drive then
		return c.drive(t)
	end
	return c.curve:At(t)
end

-- The value of a property at second t without changing the scene.
function Timeline:At(instance, property, t)
	check(self, "At")
	for _, c in self._channels do
		if c.instance == instance and c.property == property then
			return valueAt(c, t)
		end
	end
	return nil
end

-- Apply all properties at second t. Does not trigger Call and Marker.
function Timeline:Seek(t)
	check(self, "Seek")
	self.Time = t
	for _, c in self._channels do
		local value = valueAt(c, t)
		if value ~= nil then
			c.instance[c.property] = value
		end
	end
	if self.Playing then
		self._from, self._started, self._seen, self._passed = t, time(), time(), t
	end
	return self
end

local function run(self, after, upTo)
	for _, call in table.clone(self._calls) do
		if call[1] > after and call[1] <= upTo + 1e-9 then
			task.spawn(call[2])
		end
	end
end

local function halt(self)
	self.Playing = false
	if self._link then
		self._link:Disconnect()
		self._link = nil
	end
end

local function checkSpeed(speed, least)
	if type(speed) ~= "number" or not (speed >= least and speed < math.huge) then
		error(if least == 0 then "Timeline.Speed cannot be negative" else "Timeline.Speed must be greater than 0")
	end
end

-- `starting` = called from Play. A Timeline that ends immediately finishes in the next frame, so
-- the script has a chance to listen to Completed.
local function update(self, starting)
	if not self.Playing then
		return
	end
	if self.Speed ~= self._rate then
		if not pcall(checkSpeed, self.Speed, 0) then
			halt(self)
			checkSpeed(self.Speed, 0)
		end
		-- A new speed applies from the last update; time already passed is not recomputed.
		self._from += (self._seen - self._started) * self._rate
		self._started, self._rate = self._seen, self.Speed
	end
	self._seen = time()
	local raw = self._from + (time() - self._started) * self._rate
	local length = self.Length
	local passed = self._passed
	if raw < length - 1e-9 or length <= 0 and self.Looped then
		self.Time, self._passed = raw, raw
	elseif self.Looped then
		local t = raw % length
		run(self, passed, length)
		-- A new zero point: old time differences do not pile up in the next loop.
		self._from, self._started, self._passed = t, time(), t
		self.Time, passed, raw = t, -1, t
	else
		self.Time, raw = length, length
		self._passed = length
		if not starting then
			halt(self)
		end
	end
	for _, c in self._channels do
		local value = valueAt(c, self.Time)
		if value ~= nil then
			c.instance[c.property] = value
		end
	end
	run(self, passed, raw)
	if not self.Playing and self.Time == length then
		self._done:Fire()
	end
end

function Timeline:Play(from)
	check(self, "Play")
	checkSpeed(self.Speed, 1e-9)
	halt(self)
	from = duration(from or 0, "Play start time")
	self.Playing = true
	self._from, self._started, self._passed = from, time(), from - 1e-6
	self._seen, self._rate = time(), self.Speed
	self._link = R.signal(R.service("RunService"), "PreAnimation"):Connect(function()
		update(self, false)
	end)
	update(self, true)
	return self
end

function Timeline:Pause()
	check(self, "Pause")
	halt(self)
	return self
end

function Timeline:Resume()
	check(self, "Resume")
	return if self.Playing then self else self:Play(self.Time)
end

function Timeline:Stop()
	check(self, "Stop")
	halt(self)
	self.Time = 0
	return self
end

-- Turn the `Transform` tracks of Motor6Ds and Bones into an Animation for Animator:LoadAnimation.
function Timeline:ToAnimation(name)
	check(self, "ToAnimation")
	local joints = {}
	for _, c in self._channels do
		if c.property == "Transform" then
			local times, frames = {}, {}
			local count = math.max(1, math.ceil(self.Length * BAKE_FPS))
			for i = 0, count do
				local t = self.Length * i / count
				table.insert(times, t)
				table.insert(frames, valueAt(c, t))
			end
			table.insert(joints, { c.instance.Name, times, frames })
		end
	end
	if #joints == 0 then
		error("Timeline:ToAnimation needs keyframes on the Transform property of a Motor6D or Bone")
	end
	local animation = Instance.new("Animation")
	animation.Name = name or "Timeline"
	animation.AnimationId = R.clip(animation.Name, self.Length, joints, self._markers)
	return animation
end

return table.freeze({ new = Timeline.new })
