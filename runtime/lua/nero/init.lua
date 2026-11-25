---Nero-specific, versioned diagnostics. Neovim's public API is unchanged.
local M = {}

function M.info()
  assert(vim._nero_info, 'This runtime requires a Nero binary with diagnostics support')
  local info = vim._nero_info()
  info.schema = 1
  info.executable = vim.uv.fs_realpath(vim.v.progpath) or vim.v.progpath
  info.runtime = vim.uv.fs_realpath(vim.env.VIMRUNTIME or '') or vim.env.VIMRUNTIME
  info.runtimepath = vim.api.nvim_list_runtime_paths()
  local prefix = vim.fs.dirname(vim.fs.dirname(info.executable))
  local manifest = prefix .. '/.nero-install/current.json'
  local file = io.open(manifest, 'r')
  if file then
    local contents = file:read('*a')
    file:close()
    local ok, value = pcall(vim.json.decode, contents)
    info.installation = {
      manifest = manifest,
      valid = ok
        and type(value) == 'table'
        and value.schema == 1
        and type(value.build) == 'table'
        and type(value.files) == 'table',
    }
    if info.installation.valid then
      info.installation.build = value.build
    end
  end
  return info
end

return M
