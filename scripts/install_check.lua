-- Executed in a clean, separately bounded process by cargo xtask.
local info = require('nero').info()
if arg[1] == '--info-only' then
  io.stdout:write(vim.json.encode(info), '\n')
  return
end
assert(vim.uv.fs_stat(info.runtime .. '/doc/tags'), 'missing help tags')
vim.cmd.help('help')
assert(vim.bo.filetype == 'help', ':help did not open the installed documentation')
vim.cmd.enew()
local channel = vim.api.nvim_open_term(0, {})
vim.api.nvim_chan_send(channel, 'nero-install-check')
assert(
  vim.wait(2000, function()
    return vim.api.nvim_buf_get_lines(0, 0, 1, true)[1] == 'nero-install-check'
  end),
  'terminal backend did not render'
)
io.stdout:write(vim.json.encode(info), '\n')
