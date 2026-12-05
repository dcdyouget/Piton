-- Local provider setup is the first screen. Linking a network is optional in Settings.
local ds = require("@ds")
local state = require("@self/state")
local actions = require("@self/actions")
local providers = require("@self/providers")
local appearance = require("@self/appearance")
local done = require("@self/done")
local arrived = ui.shared("onboarding.arrived", true)

return function(): Node
 ui.effect(function()
  actions.apply_scheme(state.appearance:get())
 end)
 return ds.Onboarding.Frame {
  opaque = function() return not arrived:get() end,
  steps = {
   count = function(): number local _, count = state.position(state.step:get()); return count end,
   current = function(): number? local n = state.position(state.step:get()); return n end,
  },
  ui.presence(state.step, function(step: state.Step): Node
   local props = { on_back = actions.back, on_continue = actions.next }
   if step == "appearance" then return appearance(props) end
   if step == "done" then return done(props) end
   return providers(props)
  end, { w_full = true, h_full = true, mode = "wait",
   enter = { opacity = { 0, 1 }, y = { 12, 0 }, blur = { 8, 0 }, duration = 420, ease = "outExpo" },
   exit = { opacity = 0, y = -8, duration = 160, ease = "inQuad" },
  }),
 }
end
