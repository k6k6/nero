local t = require('test.testutil')
local n = require('test.functional.testnvim')()
local Screen = require('test.functional.ui.screen')

local describe, it, before_each = t.describe, t.it, t.before_each
local api, eq = n.api, t.eq

describe('terminal partial screen updates', function()
  local screen, chan

  local function send(bytes)
    api.nvim_chan_send(chan, bytes)
  end

  local function expect_lines(lines)
    screen:expect(function()
      eq(lines, api.nvim_buf_get_lines(0, 0, -1, true))
    end)
  end

  before_each(function()
    n.clear()
    n.command('set laststatus=0 cmdheight=0 noshowmode')
    screen = Screen.new(12, 5)
    chan = api.nvim_open_term(0, { force_crlf = false })
    n.feed('i')
    send('first\r\nsecond\r\nthird\r\nfourth\r\nfifth')
    expect_lines({ 'first', 'second', 'third', 'fourth', 'fifth' })
  end)

  it('keeps edits across parser boundaries and subsequent local refreshes', function()
    send('\027[2;1HS\027]2;title\007\027[4;1HF')
    expect_lines({ 'first', 'Second', 'third', 'Fourth', 'fifth' })
    send('\027[3;1HT')
    expect_lines({ 'first', 'Second', 'Third', 'Fourth', 'fifth' })
    send('\027[2;1H\027[2K')
    expect_lines({ 'first', '', 'Third', 'Fourth', 'fifth' })
  end)

  it('retains held changes after separate writes have handed off damage', function()
    send('\027[?2026h')
    send('\027[2;1HS')
    send('\027[4;1HF')
    -- Both text and cursor remain held until mode 2026 ends.
    screen:expect({
      grid = [[
        first       |
        second      |
        third       |
        fourth      |
        fifth^       |
      ]],
      unchanged = true,
    })
    send('\027[?2026l')
    expect_lines({ 'first', 'Second', 'third', 'Fourth', 'fifth' })
    send('\027[3;1HT')
    expect_lines({ 'first', 'Second', 'Third', 'Fourth', 'fifth' })
  end)

  it('restores every row across screen switches followed by a local edit', function()
    send('\027[?1049h\027[3;1Halt')
    expect_lines({ '', '', 'alt', '', '' })
    send('\027[?1049l\027[2;1HS')
    expect_lines({ 'first', 'Second', 'third', 'fourth', 'fifth' })
    send('\027c\027[3;1Hreset')
    expect_lines({ '', '', 'reset', '', '' })
  end)
end)
