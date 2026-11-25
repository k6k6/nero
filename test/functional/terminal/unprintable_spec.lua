local t = require('test.testutil')
local n = require('test.functional.testnvim')()
local Screen = require('test.functional.ui.screen')

local describe, it, before_each = t.describe, t.it, t.before_each
local api, eq = n.api, t.eq
local bom = '\239\187\191'

describe('terminal unprintable Unicode spans', function()
  local screen, chan

  local function send(bytes)
    api.nvim_chan_send(chan, bytes)
  end

  local function expect_lines(lines)
    t.retry(nil, nil, function()
      eq(lines, api.nvim_buf_get_lines(0, 0, -1, true))
    end)
  end

  before_each(function()
    n.clear()
    n.command('set laststatus=0 cmdheight=0 noshowmode scrollback=20')
    screen = Screen.new(20, 4)
    chan = n.exec_lua(function()
      _G.terminal_replies = ''
      return vim.api.nvim_open_term(0, {
        force_crlf = false,
        on_input = function(_, _, _, bytes)
          _G.terminal_replies = _G.terminal_replies .. bytes
        end,
      })
    end)
    n.feed('i')
  end)

  it('keeps original bytes and display columns across fragmented input', function()
    send('A' .. bom:sub(1, 1))
    send(bom:sub(2, 2))
    send(bom:sub(3) .. 'B' .. bom .. 'C\027[6n')
    expect_lines({ 'A' .. bom .. 'B' .. bom .. 'C', '', '', '' })
    eq('\027[1;16R', n.exec_lua('return _G.terminal_replies'))
  end)

  it('wraps an unprintable glyph before the right edge without adding text', function()
    send(('x'):rep(16) .. bom .. 'A\027[6n')
    expect_lines({ ('x'):rep(16), bom .. 'A', '', '' })
    eq('\027[2;8R', n.exec_lua('return _G.terminal_replies'))
  end)

  it('retains spans when history is restored by a height change', function()
    send(bom .. 'A\r\nB' .. bom .. 'C\r\nthird\r\nfourth\r\nfifth')
    expect_lines({ bom .. 'A', 'B' .. bom .. 'C', 'third', 'fourth', 'fifth' })
    screen:try_resize(20, 6)
    expect_lines({ bom .. 'A', 'B' .. bom .. 'C', 'third', 'fourth', 'fifth', '' })
    send('\027[1;7HZ\027[2;8HY')
    expect_lines({ bom .. 'Z', 'B' .. bom .. 'Y', 'third', 'fourth', 'fifth', '' })
  end)

  it('clears a complete span and preserves following text', function()
    send('A' .. bom .. 'B\027[1;2H\027[6X')
    expect_lines({ 'A      B', '', '', '' })
    send('\027[1;2H' .. bom)
    expect_lines({ 'A' .. bom .. 'B', '', '', '' })
  end)

  it('does not let stale continuation cells widen a replacement character', function()
    send(bom .. 'A\027[HZ')
    expect_lines({ 'Z     A', '', '', '' })
  end)

  it('preserves each display column attribute when restoring a span from history', function()
    -- Fill the row first so the continuation columns carry real background
    -- attributes. They must survive the history-to-screen conversion too.
    send('\027[48;2;18;52;86m' .. (' '):rep(20) .. '\027[H' .. bom .. 'A\027[0m')
    send('\027[2;1Hsecond\027[3;1Hthird\027[4;1Hfourth')
    expect_lines({ bom .. 'A' .. (' '):rep(13), 'second', 'third', 'fourth' })
    n.command('redraw')
    local attrs = n.fn.map(n.fn.range(1, 7), 'screenattr(1, v:val)')
    send('\r\nfifth')
    expect_lines({ bom .. 'A' .. (' '):rep(13), 'second', 'third', 'fourth', 'fifth' })
    screen:try_resize(20, 6)
    expect_lines({ bom .. 'A' .. (' '):rep(13), 'second', 'third', 'fourth', 'fifth', '' })
    n.command('redraw')
    eq(attrs, n.fn.map(n.fn.range(1, 7), 'screenattr(1, v:val)'))
  end)
end)
