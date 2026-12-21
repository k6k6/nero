local t = require('test.testutil')
local n = require('test.functional.testnvim')()
local Screen = require('test.functional.ui.screen')

local describe, it, before_each = t.describe, t.it, t.before_each
local api, eq = n.api, t.eq
local CSI = '\027['

-- Approved upstream difference: pi regular mode clears and replays its history
-- inside mode 2026. Neovim loses the reading position even when that text survives.
describe('terminal reading position across synchronized history redraws', function()
  local screen, chan, buf, lines

  local function expect_lines(expected)
    t.retry(nil, nil, function()
      eq(expected, api.nvim_buf_get_lines(buf, 0, -1, true))
    end)
  end

  local function redraw(expected, synchronized)
    local data = CSI .. '2J' .. CSI .. 'H' .. CSI .. '3J' .. table.concat(expected, '\r\n')
    if synchronized ~= false then
      data = CSI .. '?2026h' .. data .. CSI .. '?2026l'
    end
    api.nvim_chan_send(chan, data)
    expect_lines(expected)
  end

  local function read_at(row, column, top)
    api.nvim_win_set_cursor(0, { row, column or 0 })
    n.fn.winrestview({ topline = top or row })
    n.command('redraw')
  end

  local function view(win)
    return n.exec_lua(function(id)
      return vim.api.nvim_win_call(id, function()
        local saved = vim.fn.winsaveview()
        return { saved.lnum, saved.col, saved.topline }
      end)
    end, win or 0)
  end

  before_each(function()
    n.clear()
    n.command(
      'set laststatus=0 cmdheight=0 noshowmode nostartofline scrollback=10000 jumpoptions+=view'
    )
    screen = Screen.new(50, 10)
    buf = api.nvim_get_current_buf()
    chan = api.nvim_open_term(buf, { force_crlf = false })
    lines = {}
    for row = 1, 201 do
      lines[row] = ('row %06d'):format(row)
    end
    api.nvim_chan_send(chan, CSI .. '?2026h' .. table.concat(lines, '\r\n') .. CSI .. '?2026l')
    expect_lines(lines)
    read_at(100, 4, 97)
  end)

  it('preserves the view when pi changes earlier output and replays history', function()
    api.nvim_chan_send(chan, CSI .. '?2026h\r\nrow 000202' .. CSI .. '?2026l')
    lines[202] = 'row 000202'
    expect_lines(lines)
    eq({ 100, 4, 97 }, view())

    lines[50] = 'updated earlier output'
    lines[203] = 'row 000203'
    redraw(lines)
    eq({ 100, 4, 97 }, view())
    local visible = {}
    for row = 97, 106 do
      local text = lines[row]
      visible[#visible + 1] = (row == 100 and text:sub(1, 4) .. '^' .. text:sub(5) or text)
        .. (' '):rep(50 - #text)
        .. '|'
    end
    screen:expect(table.concat(visible, '\n'))
  end)

  it('follows content when earlier lines are inserted or removed', function()
    table.insert(lines, 50, 'inserted one')
    table.insert(lines, 51, 'inserted two')
    redraw(lines)
    eq({ 102, 4, 99 }, view())

    for _ = 1, 5 do
      table.remove(lines, 50)
    end
    redraw(lines)
    eq({ 97, 4, 94 }, view())
  end)

  it('uses the latest reading position when a redraw arrives in fragments', function()
    api.nvim_chan_send(chan, CSI .. '?2026h' .. CSI .. '2J' .. CSI .. 'H' .. CSI .. '3')
    api.nvim_chan_send(chan, 'J' .. table.concat(lines, '\r\n', 1, 80))
    eq(lines, api.nvim_buf_get_lines(buf, 0, -1, true))
    read_at(110, 6, 106)
    lines[202] = 'row 000202'
    api.nvim_chan_send(chan, '\r\n' .. table.concat(lines, '\r\n', 81))
    api.nvim_chan_send(chan, CSI .. '?2026l')
    expect_lines(lines)
    eq({ 110, 6, 106 }, view())
  end)

  it('keeps separate reading positions in unchanged windows', function()
    n.command('split')
    redraw(lines) -- Settle the resize frame before this no-resize ED3 case.
    local first = api.nvim_get_current_win()
    read_at(100, 4, 98)
    n.command('wincmd w')
    local second = api.nvim_get_current_win()
    read_at(120, 5, 118)
    lines[202] = 'row 000202'
    redraw(lines)
    eq({ 100, 4, 98 }, view(first))
    eq({ 120, 5, 118 }, view(second))
  end)

  it('preserves the saved reading position of a hidden buffer', function()
    n.command('enew')
    lines[100] = 'hidden: replaced line'
    lines[202] = 'row 000202'
    redraw(lines)
    n.feed('<C-^>')
    eq(buf, api.nvim_get_current_buf())
    eq({ 100, 4, 97 }, view())
    eq({ 0, 100, 5, 0 }, n.fn.getpos([['"]]))
  end)

  it('keeps following output when the Normal cursor is on the last line', function()
    n.command('normal! G0')
    lines[202] = 'row 000202'
    redraw(lines)
    eq({ 202, 0 }, api.nvim_win_get_cursor(0))
  end)

  it('keeps the terminal cursor in input mode', function()
    n.feed('i')
    lines[202] = 'row 000202'
    redraw(lines)
    t.retry(nil, nil, function()
      eq({ 202, #lines[202] }, api.nvim_win_get_cursor(0))
    end)
    eq('t', api.nvim_get_mode().mode)
  end)

  it('keeps history deletion semantics for marks and extmarks', function()
    n.fn.setpos("'m", { 0, 100, 5, 0 })
    local ns = api.nvim_create_namespace('history-redraw')
    local mark = api.nvim_buf_set_extmark(buf, ns, 99, 4, { invalidate = true })
    lines[202] = 'row 000202'
    redraw(lines)
    eq({ 100, 4, 97 }, view())
    eq({ 0, 0, 0, 0 }, n.fn.getpos("'m"))
    eq(true, api.nvim_buf_get_extmark_by_id(buf, ns, mark, { details = true })[3].invalid)
  end)

  it('does not relocate the active Visual selection independently of its start', function()
    n.feed('vj')
    lines[202] = 'row 000202'
    redraw(lines)
    eq('v', api.nvim_get_mode().mode)
    eq({ 1, 0, 1 }, view())
  end)

  it('preserves byte columns on multibyte text', function()
    lines[100] = '阅读中文 output'
    redraw(lines)
    read_at(100, 6, 97)
    lines[202] = 'row 000202'
    redraw(lines)
    eq({ 100, 6, 97 }, view())
  end)

  it('allows an output callback to inspect the buffer and poll the event loop', function()
    n.exec_lua(function(buffer)
      _G.redraw_seen = false
      local regex = vim.regex('row 000202')
      vim.api.nvim_buf_attach(buffer, false, {
        on_lines = function(_, current, _, first, _, last)
          for _, text in ipairs(vim.api.nvim_buf_get_lines(current, first, last, true)) do
            if regex:match_str(text) then
              _G.redraw_seen = true
            end
          end
        end,
      })
    end, buf)
    lines[202] = 'row 000202'
    redraw(lines)
    eq(true, n.exec_lua('return _G.redraw_seen'))
    eq({ 100, 4, 97 }, view())
  end)

  it('keeps the row when all history is replaced', function()
    local replacement = {}
    for row = 1, 202 do
      replacement[row] = ('new session %06d'):format(row)
    end
    redraw(replacement)
    eq({ 100, 4, 97 }, view())
  end)

  it('keeps the row between repeated prompts and blank lines', function()
    for _, row in ipairs({ 100, 150 }) do
      lines[row - 1], lines[row], lines[row + 1] = 'before', '', 'after'
    end
    redraw(lines)
    read_at(150, 0, 147)
    lines[202] = 'row 000202'
    redraw(lines)
    eq({ 150, 0, 147 }, view())
  end)

  it('keeps the row when the redraw duplicates its text and neighbors', function()
    lines[149], lines[150], lines[151] = lines[99], lines[100], lines[101]
    lines[202] = 'row 000202'
    redraw(lines)
    eq({ 100, 4, 97 }, view())
  end)

  it('clamps to the last available row when a synchronized clear shrinks the buffer', function()
    local replacement = { 'new prompt' }
    for _ = 2, 10 do
      replacement[#replacement + 1] = ''
    end
    redraw(replacement)
    eq({ 10, 0 }, api.nvim_win_get_cursor(0))
  end)

  it(
    'does not consume the reading position while the next synchronized frame is incomplete',
    function()
      local prefix = CSI .. '?2026h' .. CSI .. '2J' .. CSI .. 'H' .. CSI .. '3J'
      api.nvim_chan_send(
        chan,
        prefix
          .. table.concat(lines, '\r\n')
          .. CSI
          .. '?2026l'
          .. prefix
          .. table.concat(lines, '\r\n', 1, 80)
      )
      eq(lines, api.nvim_buf_get_lines(buf, 0, -1, true))
      eq({ 100, 4, 97 }, view())
      lines[202] = 'row 000202'
      api.nvim_chan_send(chan, '\r\n' .. table.concat(lines, '\r\n', 81) .. CSI .. '?2026l')
      expect_lines(lines)
      eq({ 100, 4, 97 }, view())
    end
  )

  it('clamps the column to a valid character on the restored row', function()
    -- Saved byte 4 is inside the second character of the replacement.
    lines[100] = '猫狗'
    redraw(lines)
    eq({ 100, 3, 97 }, view())
    lines[100] = 'x'
    redraw(lines)
    eq({ 100, 0, 97 }, view())
  end)

  it('keeps the row when pi changes its padding after a width change', function()
    for row = 1, #lines do
      lines[row] = ('%-50s'):format(lines[row])
    end
    redraw(lines)
    read_at(100, 4, 97)
    screen:try_resize(65, 10)
    api.nvim_chan_send(chan, CSI .. '?2026h' .. CSI .. '?2026l')
    n.poke_eventloop()
    for row = 1, #lines do
      lines[row] = ('%-65s'):format(lines[row])
    end
    redraw(lines)
    eq({ 100, 4, 97 }, view())
  end)

  it('still clears history without synchronized output', function()
    lines[202] = 'row 000202'
    redraw(lines, false)
    eq({ 1, 0, 1 }, view())
  end)

  it('does not override a cursor move made by a buffer update callback', function()
    n.command('split')
    local win = api.nvim_get_current_win()
    n.command('wincmd w')
    n.exec_lua(function(buffer, window)
      _G.callback_moves = {}
      vim.api.nvim_buf_attach(buffer, false, {
        on_lines = function()
          if vim.api.nvim_buf_line_count(buffer) == 202 then
            -- textlock restores the current cursor after a callback. A move in
            -- another window survives and must take precedence over our snapshot.
            local ok, err = pcall(vim.api.nvim_win_set_cursor, window, { 3, 2 })
            _G.callback_moves = { ok, err }
            return true
          end
        end,
      })
    end, buf, win)
    lines[202] = 'row 000202'
    redraw(lines)
    eq({ true }, n.exec_lua('return _G.callback_moves'))
    eq({ 3, 2 }, api.nvim_win_get_cursor(win))
  end)
end)
