-- Piton has no commercial cloud or Vault client. Inherited templates can read
-- the empty capability shape, but no function here dispatches a host action.
local M = {}
export type Status = {
	state: string,
	available: boolean,
	device: string?,
	credits: number?,
	error: string?,
	failed_action: string?,
	awake: number?,
	max_awake: number?,
	machines: { Machine }?,
	machine: string?,
	reach: string?,
}
export type Machine = { id: string, name: string?, vcpu: number, memory_gb: number, disk_gb: number, rate: number }
export type Disk = { used: number, capacity: number, level: string }
export type Session = {
	chat: string,
	device: string,
	state: string,
	space: string?,
	repo: string?,
	error: string?,
	failed_action: string?,
	machine: string?,
	reach: string?,
	stage: string?,
	disk: Disk?,
	wake_blocked: { reason: string?, needed: number? }?,
	expires: number?,
	restored: number?,
}
export type Repo = {
	name: string,
	private: boolean,
	branch: string?,
	clone_url: string?,
	pushed: number,
	account: string?,
	accounts: { string }?,
	installation: number?,
}
export type Now = {
	phase: string,
	status: Status?,
	repos: { Repo }?,
	repos_loading: boolean,
	repos_failure: string?,
	failure: string?,
	machine_failure: string?,
	reach_failure: string?,
}


M.now = ui.state("account_cloud", { phase = "ready", repos_loading = false, repos = {}, status = { state = "off", available = false } } :: Now)
M.sessions = ui.state("account_cloud_sessions", {} :: { Session })
M.wakes = ui.state("account_cloud_wakes", {} :: { [string]: { busy: boolean?, failure: string? } })
local function unavailable(): any
 return {
  after = function(_self: any, _ok: any, failed: any)
   if failed then failed({ message = "unavailable" }) end
  end,
  await = function(): any error("Commercial cloud is unavailable in Piton") end,
 }
end
function M.offered(): boolean return false end
function M.is_on(_s: Status?): boolean return false end
function M.on(): boolean return false end
function M.on_device(_device: string?): boolean return false end
function M.reaches(_name: string?): Repo? return nil end
function M.device(): string? return nil end
function M.session_for(_chat: string?, _device: string?): Session? return nil end
function M.reach(): string? return nil end
function M.machines(): { Machine } return {} end
function M.machine(): string? return nil end
function M.wake_state(_chat: string?): any return {} end
function M.load() end
function M.load_repos(done: (() -> ())?) if done then done() end end
function M.load_sessions(_force: boolean?) end
function M.follow(_on: () -> boolean) end
function M.sending(_id: string) end
function M.clear_failure(_chat: string) end
function M.take(_status: Status) end
function M.forget() end
M.ask_sessions = unavailable
M.ask_wake = unavailable
M.ask_sleep = unavailable
M.ask_retry = unavailable
M.ask_set_machine = unavailable
M.ask_set_reach = unavailable
M.ask_set_session_reach = unavailable
M.wake = unavailable
M.fresh = unavailable
M.resize = unavailable
M.set_machine = unavailable
M.set_reach = unavailable
M.set_session_reach = unavailable
M.usage = unavailable
M.branches = unavailable
return M
