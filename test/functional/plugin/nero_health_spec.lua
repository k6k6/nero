local t = require('test.testutil')
local n = require('test.functional.testnvim')()
local describe, it, before_each = t.describe, t.it, t.before_each

describe('Nero diagnostics', function()
  before_each(n.clear)

  it('reports the running binary and backend without changing editor state', function()
    local info = n.exec_lua([[return require('nero').info()]])
    t.eq(1, info.schema)
    t.eq(false, info.image_rendering)
    t.matches('^%x+$', info.neovim_baseline)
    t.neq('', info.executable)
    if n.fn.has('ghostty-vt') == 1 then
      t.eq('ghostty-vt', info.terminal_backend)
      t.matches('^1%.', info.ghostty.version)
      t.eq(1, n.fn.filereadable(info.ghostty.loaded_path))
      t.eq(n.fn.has('ghostty-vt-compat') == 1, info.ghostty.compatibility_flags > 0)
    else
      t.eq('rust-vterm', info.terminal_backend)
      t.eq(nil, info.ghostty)
    end
    t.eq({ '' }, n.api.nvim_buf_get_lines(0, 0, -1, true))
    t.eq(1, #n.api.nvim_list_bufs())
  end)

  it('is available through checkhealth and labels image rendering accurately', function()
    n.command('checkhealth nero')
    local report = n.curbuf_contents()
    t.matches('Active backend:', report)
    t.matches('Neovim baseline:', report)
    t.matches('Image rendering in Nero: unavailable', report)
    t.eq(nil, report:match('Failed to run healthcheck'))
    t.eq({ 'nero' }, n.fn.getcompletion('nero', 'checkhealth'))
  end)
end)
