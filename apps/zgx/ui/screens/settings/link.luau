-- This form holds credentials only until submission. The host owns private file
-- storage, endpoint validation, stable identity and engine/profile transitions.
local ds = require("@ds")
local host = require("@app/screens/settings/host")
local search = require("@app/screens/settings/search")
local M = { ID = "link", TITLE = "Link" }
export type Link = { status: string, busy: boolean?, endpoint: string?, space: string?, error: string? }
M.now = ui.shared("piton_link", { status = "disconnected" } :: Link)
search.index(M.ID, ui.t("settings.link.title"), ui.t("settings.link.terms"), {
 { key = "server", title = ui.t("settings.link.server"), terms = ui.t("settings.link.terms") },
})
local STATUS = { disconnected = true, connecting = true, connected = true, error = true, offline = true, restarting = true }
function M.view(): Node
 local endpoint = ui.use_state(M.now:peek().endpoint or "")
 local key = ui.use_state("")
 local submitting = ui.use_state(false)
 local failed = ui.use_state(false)
 ui.on_cleanup(function() key:set("") end)
 local function busy(): boolean
  return submitting:get() or M.now:get().busy == true
 end
 local function connected(): boolean return M.now:get().space ~= nil or M.now:get().status == "connected" end
 local function submit(action: string)
  if busy() then return end
  local args = nil :: any
  if action == "link.connect" then
   args = { endpoint = endpoint:peek(), key = key:peek() }
  end
  -- Clear immediately, including rejected attempts; never persist or log keys.
  key:set("")
  failed:set(false)
  submitting:set(true)
  host.call(action, args):after(function()
   submitting:set(false)
  end, function()
   submitting:set(false)
   failed:set(true)
  end)
 end
 return ds.Settings.Page {
  title = ui.t("settings.link.title"),
  ds.Settings.Section {
   description = ui.t("settings.link.description"),
   ds.Settings.Group {
    ds.Settings.Row {
     label = ui.t("settings.link.status"),
     description = function(): string
      local status = M.now:get().status
      return ui.t("settings.link.status_" .. (if STATUS[status] then status else "offline")):get()
     end,
    },
    ds.Settings.Row { label = ui.t("settings.link.endpoint"), description = function(): string return M.now:get().endpoint or "—" end },
    ds.Settings.Row { label = ui.t("settings.link.space"), description = function(): string return M.now:get().space or "—" end },
   },
   ui.show(function(): boolean return failed:get() or M.now:get().error ~= nil end,
    ds.Text { function(): string
     -- Host publishes only sanitized errors. Raw action exceptions are never shown.
     return M.now:get().error or ui.t("settings.link.failed"):get()
    end, tone = "danger" }),
  },
  ds.Settings.Section {
   search.anchor("server", ds.Settings.Group {
    ds.Settings.Row {
     label = ui.t("settings.link.server"), stacked = true,
     control = ds.TextField { value = endpoint, name = ui.t("settings.link.server"), placeholder = "server.example.com", inputmode = "url", w_full = true, disabled = busy },
    },
    ds.Settings.Row {
     label = ui.t("settings.link.key"), description = ui.t("settings.link.key_hint"), stacked = true,
     control = ds.TextField { value = key, name = ui.t("settings.link.key"), password = true, w_full = true, disabled = busy },
    },
   }),
   ui.row { gap = "$space.2",
    ds.Button {
     function(): string return ui.t(if connected() then "settings.link.replace" else "settings.link.connect"):get() end,
     disabled = function(): boolean return busy() or endpoint:get():match("^%s*$") ~= nil or key:get() == "" end,
     on_click = function() submit("link.connect") end,
    },
    ds.Button { ui.t("settings.link.reconnect"), tone = "secondary",
     disabled = function(): boolean return busy() or not M.now:get().endpoint end,
     on_click = function() submit("link.reconnect") end,
    },
    ds.Button { ui.t("settings.link.disconnect"), tone = "secondary",
     disabled = function(): boolean return busy() or M.now:get().status == "disconnected" end,
     on_click = function() submit("link.disconnect") end,
    },
   },
  },
 }
end
return M
