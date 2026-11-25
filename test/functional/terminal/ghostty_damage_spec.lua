local t = require('test.testutil')
local n = require('test.functional.testnvim')()
local Screen = require('test.functional.ui.screen')

t.describe('terminal Ghostty palette invalidation', function()
  t.it('redraws existing indexed cells after a palette-only update', function()
    n.clear()
    t.skip(n.fn.has('ghostty-vt') == 0, 'requires a build with --features ghostty-vt')
    n.command('set laststatus=0 cmdheight=0 noshowmode')
    local screen = Screen.new(12, 5)
    screen:set_default_attr_ids({
      [1] = { foreground = 0xe00000, fg_indexed = true },
      [2] = { foreground = 0x123456, fg_indexed = true },
    })
    local chan = n.api.nvim_open_term(0, { force_crlf = false })
    n.feed('i')
    n.api.nvim_chan_send(chan, '\027[31mred\027[0m\027[5;1Htail')
    screen:expect([[
      {1:red}         |
                  |*3
      tail^        |
    ]])
    -- Ghostty retains indexed cell colors. Preserve its existing palette
    -- redraw behavior when the adapter starts emitting partial damage.
    n.api.nvim_chan_send(chan, '\027]4;1;rgb:12/34/56\007')
    screen:expect([[
      {2:red}         |
                  |*3
      tail^        |
    ]])
  end)
end)
