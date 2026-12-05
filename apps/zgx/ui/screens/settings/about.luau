-- Piton release channels are not configured. This page never checks or applies updates.
local ds = require("@ds")
local search = require("@app/screens/settings/search")
local M = { ID = "about", TITLE = "About & updates" }
M.RELEASES = "https://github.com/dcdyouget/Piton/releases"
M.WEBSITE = "https://github.com/dcdyouget/Piton"
M.now = ui.shared("about", { app_version = "", available = false } :: any)
search.index(M.ID, ui.t("settings.about.title"), ui.t("settings.about.terms"), {
 { key = "version", title = ui.t("settings.about.version.label"), terms = ui.t("settings.about.version.terms") },
})
function M.view(): Node
 return ds.Settings.Page {
  title = ui.t("settings.about.title"),
  ds.Settings.Section {
   ds.Settings.Group {
    search.anchor("version", ds.Settings.Row {
     label = "Piton", lead = ds.Icon { name = "piton-logo", size = 32 }, description = function(): string
      local now = M.now:get()
      return now.app_version .. (if now.app_build then " · " .. now.app_build else "")
     end,
    }),
    ds.Settings.Row { label = ui.t("settings.about.engine_label"), description = function(): string return M.now:get().engine_version or "—" end },
    ds.Settings.Row { label = ui.t("settings.about.manual_updates"), description = ui.t("settings.about.manual_updates_hint") },
   },
  },
 }
end
return M
