local info = require('nero').info()
assert(info.terminal_backend == 'ghostty-vt')
assert(info.ghostty ~= nil)
io.stdout:write(vim.json.encode(info), '\n')
