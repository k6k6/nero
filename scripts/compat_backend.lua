local info = require('nero').info()
local backend = assert(arg[1])
if backend == 'default' then
  assert(info.terminal_backend == 'rust-vterm')
  assert(info.ghostty == nil)
else
  assert(info.terminal_backend == 'ghostty-vt')
  assert(info.ghostty.compatibility_flags == (backend == 'patched' and 15 or 0))
end
io.stdout:write(vim.json.encode(info), '\n')
