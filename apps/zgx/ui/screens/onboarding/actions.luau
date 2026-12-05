local state = require("./state")
local material = require("@ds/material")
local palettes = require("@ds/palettes")
local M = {}
function M.go(step: state.Step)
 state.step:set(if step == "appearance" or step == "done" then step else "providers")
end
function M.finished(step: state.Step)
 if step ~= "appearance" and step ~= "providers" then return end
 local done = table.clone(state.device_done:peek())
 done[step] = true
 state.device_done:set(done)
end
function M.next()
 local step = state.step:peek()
 M.finished(step)
 M.go(if step == "providers" then "appearance" else "done")
end
function M.back()
 M.go(if state.step:peek() == "done" then "appearance" else "providers")
end
function M.start_run(_account_done: { string })
 state.path:set("skipped")
 M.go("providers")
end
function M.apply_scheme(mode: state.Appearance)
 if mode == "system" then
  ui.theme.follow_system { dark = palettes.scheme.dark, light = palettes.scheme.light }
  ui.invoke("appearance", ui.null)
 else
  ui.theme.follow_system(false)
  ui.theme.current:set(if mode == "dark" then palettes.scheme.dark else palettes.scheme.light)
  ui.invoke("appearance", mode == "dark")
 end
end
function M.appearance(mode: state.Appearance)
 state.appearance:set(mode)
 M.apply_scheme(mode)
end
M.frosted = material.frosted
function M.finish() ui.invoke("app.open_main") end
-- Legacy gallery/template callbacks cannot launch an account flow.
function M.asking(): boolean return false end
function M.start_sign_in(_kind: state.Account) M.go("providers") end
function M.cancel_sign_in() end
function M.skip_sign_in() M.go("providers") end
function M.signed_in() M.go("providers") end
function M.signed_out() M.go("providers") end
function M.sign_in_failed() end
function M.claimed_username(_card: any) M.go("providers") end
function M.has_username() M.go("providers") end
function M.existing_org(_orgs: any): any return nil end
function M.work_in(_org: any) end
function M.forget_org() end
function M.org_made(_id: string, _name: string) M.go("providers") end
return M
