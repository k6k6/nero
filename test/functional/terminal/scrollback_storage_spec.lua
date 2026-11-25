local t = require('test.testutil')
local n = require('test.functional.testnvim')()
local Screen = require('test.functional.ui.screen')

local describe, it, before_each = t.describe, t.it, t.before_each
local api, eq = n.api, t.eq

describe('terminal scrollback storage', function()
  local screen, chan
  local width = 30

  local function line(number)
    return ('row %03d'):format(number)
  end

  local function send_lines(first, last, colored)
    local lines = {}
    for number = first, last do
      local text = line(number)
      if colored then
        local color = number % 2 == 0 and '18;52;86' or '101;67;33'
        text = '\027[38;2;' .. color .. 'm' .. text .. '\027[0m'
      end
      lines[#lines + 1] = text .. '\r\n'
    end
    api.nvim_chan_send(chan, table.concat(lines))
  end

  local function expect_lines(first, last, tail)
    local expected = {}
    for number = first, last do
      expected[#expected + 1] = line(number)
    end
    expected[#expected + 1] = tail or ''
    t.retry(nil, nil, function()
      eq(expected, api.nvim_buf_get_lines(0, 0, -1, true))
    end)
  end

  local function expect_colored_screen(first, last)
    local rows = {}
    for number = first, last do
      local text = line(number)
      rows[#rows + 1] = ('{%d:%s}%s|'):format(
        number % 2 == 0 and 1 or 2,
        text,
        (' '):rep(width - #text)
      )
    end
    rows[#rows + 1] = '^' .. (' '):rep(width) .. '|'
    screen:expect(table.concat(rows, '\n'))
  end

  before_each(function()
    n.clear()
    n.command('set laststatus=0 cmdheight=0 noshowmode')
    screen = Screen.new(width, 6)
    chan = api.nvim_open_term(0, { force_crlf = false })
  end)

  it('keeps the newest lines through repeated eviction, limit changes, and clearing', function()
    api.nvim_set_option_value('scrollback', 7, { buf = 0 })
    -- Each batch replaces the entire retained history several times. Flush
    -- between batches so both pending and already refreshed rows are covered.
    for batch = 1, 3 do
      send_lines((batch - 1) * 41 + 1, batch * 41)
      expect_lines(batch * 41 - 11, batch * 41)
    end

    api.nvim_set_option_value('scrollback', 3, { buf = 0 })
    expect_lines(116, 123)

    api.nvim_set_option_value('scrollback', 11, { buf = 0 })
    -- An increased limit takes effect on the next terminal refresh. Wait for
    -- visible output without scrolling before sending the next batch.
    api.nvim_chan_send(chan, 'ready')
    expect_lines(116, 123, 'ready')
    api.nvim_chan_send(chan, '\r\027[2K')
    send_lines(124, 151)
    expect_lines(136, 151)

    api.nvim_chan_send(chan, '\027[3J')
    expect_lines(147, 151)
    send_lines(152, 191)
    expect_lines(176, 191)

    api.nvim_set_option_value('scrollback', 1, { buf = 0 })
    send_lines(192, 211)
    expect_lines(206, 211)
  end)

  it('restores retained rows and their colors when growing after repeated eviction', function()
    api.nvim_set_option_value('scrollback', 8, { buf = 0 })
    screen:set_default_attr_ids({
      [1] = { foreground = 0x123456 },
      [2] = { foreground = 0x654321 },
    })
    send_lines(1, 80, true)
    expect_lines(68, 80)
    n.feed('i')
    expect_colored_screen(76, 80)

    screen:try_resize(width, 10)
    expect_colored_screen(72, 80)
    expect_lines(68, 80)

    -- Shrinking beyond the remaining history capacity evicts the oldest
    -- rows. Growing again must restore the newest rows in their original order.
    screen:try_resize(width, 4)
    expect_colored_screen(78, 80)
    expect_lines(70, 80)

    screen:try_resize(width, 9)
    expect_colored_screen(73, 80)
    expect_lines(70, 80)

    send_lines(81, 120, true)
    expect_colored_screen(113, 120)
    expect_lines(105, 120)
  end)
end)
