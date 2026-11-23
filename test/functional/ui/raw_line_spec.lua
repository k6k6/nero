local t = require('test.testutil')
local n = require('test.functional.testnvim')()
local Screen = require('test.functional.ui.screen')

local describe, it, before_each = t.describe, t.it, t.before_each
local clear, command, feed, api = n.clear, n.command, n.feed, n.api

for _, linegrid in ipairs({ false, true }) do
  describe(('raw line updates (ext_linegrid=%s)'):format(linegrid), function()
    local screen
    before_each(function()
      clear()
      command('set nowrap laststatus=0 noruler noshowcmd noshowmode')
      screen = Screen.new(12, 4, { ext_linegrid = linegrid })
    end)

    it('preserves adjacent rows during partial updates and clear-only updates', function()
      api.nvim_buf_set_lines(0, 0, -1, false, { 'ABCDEFGHIJKL', 'mnopqrstuvwx', '0123456789ab' })
      screen:expect([[
        ^ABCDEFGHIJKL|
        mnopqrstuvwx|
        0123456789ab|
                    |
      ]])
      feed('0lrZ')
      screen:expect([[
        A^ZCDEFGHIJKL|
        mnopqrstuvwx|
        0123456789ab|
                    |
      ]])
      api.nvim_set_current_line('AZC')
      screen:expect([[
        A^ZC         |
        mnopqrstuvwx|
        0123456789ab|
                    |
      ]])
      feed('0D')
      screen:expect([[
        ^            |
        mnopqrstuvwx|
        0123456789ab|
                    |
      ]])
    end)

    it('preserves wide and composed cells across sparse updates and resize', function()
      api.nvim_buf_set_lines(0, 0, -1, false, { 'A漢é🧑‍🌾Z', 'row2', 'row3' })
      screen:expect([[
        ^A漢é🧑‍🌾Z     |
        row2        |
        row3        |
                    |
      ]])
      feed('lrx')
      screen:expect([[
        A^xé🧑‍🌾Z      |
        row2        |
        row3        |
                    |
      ]])
      feed('r漢')
      screen:expect([[
        A^漢é🧑‍🌾Z     |
        row2        |
        row3        |
                    |
      ]])
      screen:try_resize(24, 4)
      screen:expect([[
        A^漢é🧑‍🌾Z                 |
        row2                    |
        row3                    |
                                |
      ]])
      screen:try_resize(14, 4)
      screen:expect([[
        A^漢é🧑‍🌾Z       |
        row2          |
        row3          |
                      |
      ]])
    end)
  end)
end
