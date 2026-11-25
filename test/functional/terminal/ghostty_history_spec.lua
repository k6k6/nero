local t = require('test.testutil')
local n = require('test.functional.testnvim')()
local Screen = require('test.functional.ui.screen')

local describe, it, before_each = t.describe, t.it, t.before_each
local api, eq, exec_lua = n.api, t.eq, n.exec_lua

-- These are editor scrollback contracts shared by both terminal backends.
-- The large bursts cross the experimental Ghostty backend's native history
-- eviction boundary, independently of the editor's configured history limit.
describe('terminal history synchronization', function()
  local screen, chan

  local function line(number)
    return ('row %06d'):format(number)
  end

  local function open_terminal(scrollback)
    n.command('set scrollback=' .. scrollback)
    chan = api.nvim_open_term(0, { force_crlf = false })
  end

  local function send_lines(first, last, prefix, plain)
    exec_lua(function(id, start, stop, before, uncolored)
      local data = { before or '' }
      for number = start, stop do
        local text = ('row %06d'):format(number)
        -- Color the retained tail, including both sides of the history/screen
        -- boundary, without adding formatting overhead to the whole burst.
        if not uncolored and number > stop - 32 then
          local color = number % 2 == 0 and '18;52;86' or '101;67;33'
          text = '\027[38;2;' .. color .. 'm' .. text .. '\027[0m'
        end
        data[#data + 1] = text .. '\r\n'
      end
      vim.api.nvim_chan_send(id, table.concat(data))
    end, chan, first, last, prefix, plain)
  end

  local function expect_lines(first, last, blanks)
    t.retry(nil, nil, function()
      -- Compare in the editor so a failure with 100,000 retained rows reports
      -- the first mismatch rather than dumping the entire buffer over RPC.
      eq(
        true,
        exec_lua(function(start, stop, trailing)
          local lines = vim.api.nvim_buf_get_lines(0, 0, -1, true)
          local count = stop - start + 1 + trailing
          if #lines ~= count then
            return { expected_count = count, actual_count = #lines }
          end
          for index, text in ipairs(lines) do
            local number = start + index - 1
            local expected = number <= stop and ('row %06d'):format(number) or ''
            if text ~= expected then
              return { row = index, expected = expected, actual = text }
            end
          end
          return true
        end, first, last, blanks or 1)
      )
    end)
  end

  before_each(function()
    n.clear()
    n.command('set laststatus=0 cmdheight=0 noshowmode')
    screen = Screen.new(32, 8)
    screen:set_default_attr_ids({
      [1] = { foreground = 0x123456 },
      [2] = { foreground = 0x654321 },
    })
  end)

  it('keeps accepting ordered history after repeated native eviction', function()
    open_terminal(7)
    send_lines(1, 99000)
    expect_lines(98987, 99000)
    send_lines(99001, 110000)
    expect_lines(109987, 110000)
    send_lines(110001, 160000)
    expect_lines(159987, 160000)

    n.command('normal! gg')
    screen:expect({
      any = {
        vim.pesc('{2:^' .. line(159987) .. '}'),
        vim.pesc('{1:' .. line(159988) .. '}'),
        vim.pesc('{2:' .. line(159993) .. '}'),
        vim.pesc('{1:' .. line(159994) .. '}'),
      },
    })
  end)

  it('retains every requested row when output exceeds a large history limit', function()
    open_terminal(100000)
    send_lines(1, 110000)
    expect_lines(9994, 110000)
    send_lines(110001, 123456)
    expect_lines(23450, 123456)
  end)

  it('does not restore editor-evicted rows when growing past retained history', function()
    open_terminal(7)
    send_lines(1, 64)
    expect_lines(51, 64)
    local ns = api.nvim_create_namespace('history')
    local mark = api.nvim_buf_set_extmark(0, ns, 9, 2, {})

    screen:try_resize(32, 24)
    expect_lines(51, 64, 10)
    eq({ 9, 2 }, api.nvim_buf_get_extmark_by_id(0, ns, mark, {}))

    api.nvim_chan_send(chan, 'X')
    local expected = {}
    for number = 51, 64 do
      expected[#expected + 1] = line(number)
    end
    expected[#expected + 1] = 'X'
    for _ = 1, 9 do
      expected[#expected + 1] = ''
    end
    t.retry(nil, nil, function()
      eq(expected, api.nvim_buf_get_lines(0, 0, -1, true))
    end)
  end)

  it('clears history before output in the same write and keeps it cleared on resize', function()
    open_terminal(7)
    send_lines(1, 64)
    expect_lines(51, 64)
    local ns = api.nvim_create_namespace('history')
    local mark = api.nvim_buf_set_extmark(0, ns, 12, 2, {})

    -- No intervening escape sequence may flush the clear before the newline
    -- scrolls another row into history.
    send_lines(65, 67, '\027[3J', true)
    expect_lines(58, 67)
    eq({ 5, 2 }, api.nvim_buf_get_extmark_by_id(0, ns, mark, {}))
    send_lines(68, 70, '\027[3J', true)
    expect_lines(61, 70)
    eq({ 2, 2 }, api.nvim_buf_get_extmark_by_id(0, ns, mark, {}))

    screen:try_resize(32, 16)
    expect_lines(61, 70, 6)
    eq({ 2, 2 }, api.nvim_buf_get_extmark_by_id(0, ns, mark, {}))
  end)

  it('preserves short history lines and extmarks across width changes', function()
    open_terminal(7)
    send_lines(1, 64)
    expect_lines(51, 64)
    local ns = api.nvim_create_namespace('history')
    local mark = api.nvim_buf_set_extmark(0, ns, 3, 2, {})

    screen:try_resize(40, 8)
    expect_lines(51, 64)
    eq({ 3, 2 }, api.nvim_buf_get_extmark_by_id(0, ns, mark, {}))
    screen:try_resize(24, 8)
    expect_lines(51, 64)
    eq({ 3, 2 }, api.nvim_buf_get_extmark_by_id(0, ns, mark, {}))
  end)

  it('clears history when ED3 is fragmented across writes before scrolling', function()
    open_terminal(7)
    send_lines(1, 64)
    expect_lines(51, 64)
    local ns = api.nvim_create_namespace('history')
    local mark = api.nvim_buf_set_extmark(0, ns, 12, 2, {})

    api.nvim_chan_send(chan, '\027')
    api.nvim_chan_send(chan, '[')
    api.nvim_chan_send(chan, '3')
    api.nvim_chan_send(chan, 'Jrow 000065\r\n')
    expect_lines(58, 65)
    eq({ 5, 2 }, api.nvim_buf_get_extmark_by_id(0, ns, mark, {}))
  end)
end)
