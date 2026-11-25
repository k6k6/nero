local t = require('test.testutil')
local n = require('test.functional.testnvim')()
local Screen = require('test.functional.ui.screen')

local describe, it, before_each = t.describe, t.it, t.before_each
local api, eq = n.api, t.eq

describe('terminal line editing cursor position', function()
  local screen, chan

  before_each(function()
    n.clear()
    n.command('set laststatus=0 cmdheight=0 noshowmode')
    screen = Screen.new(12, 4)
    chan = api.nvim_open_term(0, { force_crlf = false })
    n.feed('i')
  end)

  local function send(text)
    api.nvim_chan_send(chan, text)
  end

  local function fill()
    send('FIRST\027[2;1HSECOND\027[3;1HTHIRD\027[4;1HFOURTH\027[2;4H')
  end

  it('preserves the column while inserting a line', function()
    fill()
    send('\027[L!')
    screen:expect([[
      FIRST       |
         !^        |
      SECOND      |
      THIRD       |
    ]])
    eq({ 'FIRST', '   !', 'SECOND', 'THIRD' }, api.nvim_buf_get_lines(0, 0, -1, true))
  end)

  it('preserves the column while deleting lines with an explicit count', function()
    fill()
    send('\027[2M!')
    screen:expect([[
      FIRST       |
      FOU!^TH      |
                  |*2
    ]])
    eq({ 'FIRST', 'FOU!TH', '', '' }, api.nvim_buf_get_lines(0, 0, -1, true))
  end)

  it('keeps the column with horizontal and vertical scrolling margins', function()
    send('TOP\027[?69h\027[3;9s\027[2;3r\027[2;5H\027[L!')
    screen:expect('TOP         |\n    !^       |\n            |*2')
    send('\027[2;5H\027[M?')
    screen:expect('TOP         |\n    ?^       |\n            |*2')
    eq({ 'TOP', '    ?', '', '' }, api.nvim_buf_get_lines(0, 0, -1, true))
  end)

  it('preserves the column when echoed legacy mouse reports delete the bottom line', function()
    -- The raw tty fixture echoes these reports as output, where ESC [ M is
    -- DL. The second report erases the first report without moving its cursor
    -- column. This also occurs before suspending and resuming a terminal job.
    send('TOP\027[4;1H\027[M"!!')
    screen:expect('TOP         |\n            |*2\n"!!^         |')
    send('\027[')
    send('M#!!')
    screen:expect('TOP         |\n            |*2\n   #!!^      |')
    eq({ 'TOP', '', '', '   #!!' }, api.nvim_buf_get_lines(0, 0, -1, true))
  end)
end)
