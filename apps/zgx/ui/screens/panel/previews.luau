-- Remote webpage previews are removed; terminal streams and provider OAuth
-- remain host services and do not use this UI module.
local M = {}
M.SETTLE_MS = 5000
M.GRACE_MS = 10000
function M.use(_chat: string): () -> () return function() end end
function M.services(_chat: string?): { any } return {} end
function M.looking(_chat: string?): boolean return false end
function M.trouble(_chat: string?): string? return nil end
function M.hold(_chat: () -> string?): () -> { any } return function(): { any } return {} end end
return M
