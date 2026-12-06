local ds = require("@ds")
local locale = require("@ds/locale")
local host = require("@app/screens/settings/host")
local search = require("@app/screens/settings/search")

local M = { ID = "about", TITLE = "About & updates" }
M.now = ui.shared("about", { app_version = "", available = false } :: any)

search.index(M.ID, ui.t("settings.about.title"), ui.t("settings.about.terms"), {
	{ key = "version", title = ui.t("settings.about.version.label"), terms = ui.t("settings.about.version.terms") },
	{ key = "updates", title = ui.t("settings.about.updates.label"), terms = ui.t("settings.about.updates.terms") },
})

local function s(key: string, args: { [string]: any }?): string
	return locale.s(`settings.about.state.{key}`, args)
end

local function describe(a: any): (string, string, string?)
	if not a.self_updating then
		return locale.s("settings.about.manual_updates"), locale.s("settings.about.manual_updates_hint"), nil
	elseif a.blocker then
		return s("held", { version = a.latest or a.app_version }), a.blocker, nil
	elseif a.flow == "installing" or a.flow == "installed" then
		return s("installing"), s("installing_line"), nil
	elseif a.flow == "downloading" then
		return s("downloading", { version = a.flow_version }), s("downloading_line"), nil
	elseif a.flow == "ready" then
		return s("ready", { version = a.flow_version }), s(a.notice or "ready_line"), "restart"
	elseif a.checking then
		return s("checking"), s("checking_line"), nil
	elseif a.error then
		return s("couldnt_check"), a.error, "check"
	elseif a.held then
		return s("held", { version = a.latest or "" }), a.held, "check"
	elseif a.flow == "failed" and a.available then
		return s("failed", { version = a.flow_version }), a.flow_error or s("failed_line"), "download"
	elseif a.available and a.latest then
		return s("available", { version = a.latest }), s("you_have", { version = a.app_version }), "download"
	elseif a.checked_at then
		return s("up_to_date"), s("you_have", { version = a.app_version }), "check"
	end
	return s("unchecked"), s("you_have", { version = a.app_version }), "check"
end

function M.check()
	local a = M.now:peek()
	if not a.self_updating or a.blocker or a.checking then return end
	host.call("about.check"):after(function() end, function() end)
end

local function act()
	local _, _, action = describe(M.now:peek())
	if action == "check" then
		M.check()
	elseif action then
		host.call("about.apply", { action = action }):after(function() end, function(err: any)
			local a = M.now:peek()
			-- The host normally puts the failure next to the retry button.
			if a.flow ~= "failed" and not a.notice then
				ds.toast.show { title = s("couldnt_update"), body = err.message, tone = "danger" }
			end
		end)
	end
end

function M.view(): Node
	return ds.Settings.Page {
		title = ui.t("settings.about.title"),
		ds.Settings.Section {
			ds.Settings.Group {
				search.anchor("version", ds.Settings.Row {
					label = "Piton",
					lead = ds.Icon { name = "piton-logo", size = 32 },
					description = function(): string
						local a = M.now:get()
						return a.app_version .. (if a.app_build and a.app_build ~= "" then " · " .. a.app_build else "")
					end,
				}),
				ds.Settings.Row {
					label = ui.t("settings.about.engine_label"),
					description = function(): string return M.now:get().engine_version or "—" end,
				},
			},
		},
		ds.Settings.Section {
			title = ui.t("settings.about.updates_section"),
			ds.Settings.Group {
				search.anchor("updates", ds.Settings.Row {
					label = function(): string
						local title = describe(M.now:get())
						return title
					end,
					description = function(): string
						local _, line = describe(M.now:get())
						return line
					end,
					control = ui.show(function(): boolean
						local _, _, action = describe(M.now:get())
						return action ~= nil
					end, ds.Button {
						function(): string
							local _, _, action = describe(M.now:get())
							return if action then s(action) else ""
						end,
						size = "sm",
						on_click = act,
					}),
				}),
			},
		},
	}
end

return M
