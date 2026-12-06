local kit = require("@demos/example_kit")
local parts = require("@demos/providers_parts")

local shown = ui.state("ex_add_state", "browse")

return {
	id = "ex_add_agent",
	title = "Add an agent",
	about = "Settings → Providers → Add an agent: the registry's agents searched, with maker, version, license and source, instructions for external installation, and a form to connect an existing agent command.",
	demo = function()
		ui.effect(function()
			local s = shown:get()
			if s == "browse" then
				parts.view:set("add")
			elseif s == "own" then
				parts.view:set("own")
			else
				parts.view:set("agent:gemini")
			end
		end)
		return kit.stage {
			states = {
				{ value = "browse", label = "Browse" },
				{ value = "details", label = "Details" },
				{ value = "own", label = "Your own" },
			},
			state = shown,
			w = 900,
			h = 640,
			kit.settings {
				page = "providers",
				ui.presence(function(): string
					return parts.view:get()
				end, function(view: string): Node
					return parts.page_for(view)
				end, { w_full = true, enter = { opacity = { 0, 1 }, y = { 6, 0 }, duration = 160 }, exit = { opacity = 0, duration = 80 }, mode = "wait" }),
			},
		}
	end,
}
