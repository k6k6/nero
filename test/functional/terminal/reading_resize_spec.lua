local t = require('test.testutil')
local n = require('test.functional.testnvim')()
local Screen = require('test.functional.ui.screen')
local api, eq = n.api, t.eq
local CSI = '\027['

local function rows_at_width(lines, width)
  local rows = {}
  for _, line in ipairs(lines) do
    if #line == 0 then
      rows[#rows + 1] = ''
    end
    for col = 1, #line, width do
      rows[#rows + 1] = line:sub(col, col + width - 1)
    end
  end
  return rows
end

local function setup(width, height, length)
  n.clear()
  n.command('set laststatus=0 cmdheight=0 noshowmode scrolloff=0 scrollback=10000')
  local screen = Screen.new(width, height)
  local lines = {}
  for row = 1, 201 do
    lines[row] = ('row %06d'):format(row) .. ('x'):rep(length or 0)
  end
  if not length then
    lines[50] = ('long text '):rep(12)
  end
  local chan = api.nvim_open_term(0, { force_crlf = false })
  api.nvim_chan_send(chan, table.concat(lines, '\r\n'))
  local function wait(width_now)
    local expected = rows_at_width(lines, width_now)
    t.retry(nil, nil, function()
      eq(expected, api.nvim_buf_get_lines(0, 0, #expected, true))
    end)
    n.command('redraw')
  end
  local function replay()
    api.nvim_chan_send(
      chan,
      CSI
        .. '?2026h'
        .. CSI
        .. '2J'
        .. CSI
        .. 'H'
        .. CSI
        .. '3J'
        .. table.concat(lines, '\r\n')
        .. CSI
        .. '?2026l'
    )
    n.poke_eventloop()
  end
  wait(width)
  return screen, lines, chan, wait, replay
end

local function read_at(row, col)
  api.nvim_win_set_cursor(0, { row, col or 4 })
  n.command('normal! zz')
end

local function watch_requests()
  n.command('autocmd! nvim.terminal TermRequest')
  n.exec_lua([[
    _G.reading_requests = 0
    vim.api.nvim_create_autocmd('TermRequest', { callback = function()
      _G.reading_requests = _G.reading_requests + 1
    end })
  ]])
end

local function send_refresh(chan, bytes)
  local before = n.exec_lua('return _G.reading_requests')
  api.nvim_chan_send(chan, bytes .. '\027]777;refresh\007')
  t.retry(nil, nil, function()
    t.eq(before + 1, n.exec_lua('return _G.reading_requests'))
  end)
end

t.describe('terminal resize keeps the buffer row', function()
  for _, splitkeep in ipairs({ 'cursor', 'screen', 'topline' }) do
    for _, case in ipairs({
      { 'width', { { 35, 10 }, { 50, 10 } } },
      { 'height', { { 50, 6 }, { 50, 10 } } },
      { 'both', { { 35, 6 }, { 50, 10 } } },
    }) do
      t.it(('keeps the same row on %s resize, splitkeep=%s'):format(case[1], splitkeep), function()
        local screen, _, _, wait = setup(50, 10)
        n.command('set splitkeep=' .. splitkeep)
        read_at(100)
        for _, size in ipairs(case[2]) do
          screen:try_resize(unpack(size))
          wait(size[1])
          eq({ 100, 4 }, api.nvim_win_get_cursor(0))
        end
      end)
    end
  end

  for _, wrap in ipairs({ false, true }) do
    t.it('clamps an out-of-range row to the last row at bottom, wrap=' .. tostring(wrap), function()
      local screen, _, _, wait = setup(20, 10, 20)
      n.command('setlocal ' .. (wrap and 'wrap' or 'nowrap'))
      read_at(390, 8)
      screen:try_resize(50, 10)
      wait(50)
      local last = api.nvim_buf_line_count(0)
      t.ok(last < 390)
      eq(last, api.nvim_win_get_cursor(0)[1])
      eq(api.nvim_win_get_height(0), n.fn.winline())
    end)
  end

  t.it('does not follow a new tail when the old last row still exists', function()
    local screen, _, _, wait = setup(50, 10)
    local last = api.nvim_buf_line_count(0)
    read_at(last, 0)
    screen:try_resize(35, 10)
    wait(35)
    t.ok(api.nvim_buf_line_count(0) > last)
    eq({ last, 0 }, api.nvim_win_get_cursor(0))
  end)

  t.it('clamps the saved byte column to a valid character', function()
    local screen, _, _, wait = setup(50, 10)
    read_at(51, 40)
    screen:try_resize(35, 10)
    wait(35)
    local cursor = api.nvim_win_get_cursor(0)
    eq(51, cursor[1])
    eq(#api.nvim_get_current_line() - 1, cursor[2])
  end)

  t.it('keeps the numeric row through resize replay, then follows a no-resize ED3', function()
    local screen, lines, _, wait, replay = setup(50, 10)
    read_at(100)
    screen:try_resize(35, 8)
    wait(35)
    table.insert(lines, 20, 'inserted before the reader')
    replay()
    wait(35)
    eq({ 100, 4 }, api.nvim_win_get_cursor(0))
    table.insert(lines, 20, 'another insertion')
    replay()
    wait(35)
    eq({ 101, 4 }, api.nvim_win_get_cursor(0))
  end)

  t.it('retains the numeric row through a forced partial resize replay', function()
    local screen, lines, chan, wait, replay = setup(50, 10)
    read_at(100)
    screen:try_resize(35, 8)
    wait(35)
    n.command('autocmd! nvim.terminal TermRequest')
    n.exec_lua([[vim.api.nvim_create_autocmd('TermRequest', { callback = function() end })]])
    table.insert(lines, 20, 'inserted before the reader')
    api.nvim_chan_send(
      chan,
      CSI
        .. '?2026h'
        .. CSI
        .. '2J'
        .. CSI
        .. 'H'
        .. CSI
        .. '3J'
        .. table.concat(lines, '\r\n', 1, 40)
        .. '\r\n\027]777;partial\007'
    )
    n.poke_eventloop()
    t.ok(api.nvim_buf_line_count(0) < 100)
    api.nvim_chan_send(chan, table.concat(lines, '\r\n', 41) .. CSI .. '?2026l')
    wait(35)
    eq({ 100, 4 }, api.nvim_win_get_cursor(0))
    table.insert(lines, 20, 'another insertion without resize')
    replay()
    wait(35)
    eq({ 101, 4 }, api.nvim_win_get_cursor(0))
  end)

  t.it('distinguishes resized and unchanged windows of the same terminal', function()
    local _, lines, _, wait, replay = setup(50, 10)
    local normal = api.nvim_get_current_win()
    local floating = api.nvim_open_win(0, true, {
      relative = 'editor',
      row = 0,
      col = 0,
      width = 30,
      height = 5,
      style = 'minimal',
    })
    replay()
    wait(50)
    api.nvim_win_set_cursor(normal, { 100, 4 })
    read_at(120)
    local old_width = api.nvim_win_get_width(normal)
    api.nvim_win_set_width(floating, 25)
    n.poke_eventloop()
    eq(old_width, api.nvim_win_get_width(normal))
    table.insert(lines, 20, 'inserted before both readers')
    replay()
    wait(50)
    eq({ 120, 4 }, api.nvim_win_get_cursor(floating))
    eq({ 101, 4 }, api.nvim_win_get_cursor(normal))
  end)

  t.it('does not override a user move after resize', function()
    local screen, lines, _, wait, replay = setup(50, 10)
    read_at(100)
    screen:try_resize(35, 8)
    wait(35)
    read_at(10, 2)
    table.insert(lines, 20, 'inserted after the new cursor')
    replay()
    wait(35)
    eq({ 10, 2 }, api.nvim_win_get_cursor(0))
  end)

  t.it('still follows the VT cursor in Terminal mode', function()
    local screen, _, _, wait = setup(50, 10)
    n.feed('i')
    eq('t', api.nvim_get_mode().mode)
    screen:try_resize(35, 8)
    wait(35)
    eq('t', api.nvim_get_mode().mode)
    eq(api.nvim_buf_line_count(0), api.nvim_win_get_cursor(0)[1])
  end)
  t.it('keeps the original row after a preliminary frame and clear outside sync', function()
    local screen, lines, chan, wait, replay = setup(50, 10)
    read_at(100)
    screen:try_resize(35, 8)
    wait(35)
    api.nvim_chan_send(chan, CSI .. '?2026h' .. CSI .. '?2026l')
    n.poke_eventloop()
    n.command('autocmd! nvim.terminal TermRequest')
    n.exec_lua([[vim.api.nvim_create_autocmd('TermRequest', { callback = function() end })]])
    api.nvim_chan_send(chan, CSI .. '2J' .. CSI .. '3J' .. CSI .. 'H' .. '\027]777;cleared\007')
    n.poke_eventloop()
    t.ok(api.nvim_buf_line_count(0) < 100)
    api.nvim_chan_send(chan, CSI .. '?2026h')
    table.insert(lines, 20, 'inserted before the reader')
    api.nvim_chan_send(chan, table.concat(lines, '\r\n', 1, 40) .. '\r\n\027]777;partial\007')
    n.poke_eventloop()
    t.ok(api.nvim_buf_line_count(0) < 100)
    api.nvim_chan_send(chan, table.concat(lines, '\r\n', 41) .. CSI .. '?2026l')
    wait(35)
    eq({ 100, 4 }, api.nvim_win_get_cursor(0))
    table.insert(lines, 20, 'next independent ED3')
    replay()
    wait(35)
    eq({ 101, 4 }, api.nvim_win_get_cursor(0))
  end)

  t.it('releases resize state for later independent output after plain replay', function()
    local screen, _, chan, wait = setup(20, 10, 20)
    read_at(390, 8)
    screen:try_resize(50, 10)
    wait(50)
    api.nvim_chan_send(chan, '\r\nfirst independent output')
    t.retry(nil, nil, function()
      eq('first independent output', api.nvim_buf_get_lines(0, -2, -1, false)[1])
    end)
    n.command('redraw')
    api.nvim_chan_send(chan, '\r\nsecond independent output')
    t.retry(nil, nil, function()
      eq('second independent output', api.nvim_buf_get_lines(0, -2, -1, false)[1])
    end)
    n.command('redraw')
    eq(api.nvim_buf_line_count(0), api.nvim_win_get_cursor(0)[1])
  end)

  t.it('retains the original row through segmented CSI and OSC boundaries', function()
    local screen, lines, chan, wait = setup(50, 10)
    read_at(100)
    screen:try_resize(35, 8)
    wait(35)
    watch_requests()
    for _, bytes in ipairs({ CSI, '3', 'J' }) do
      api.nvim_chan_send(chan, bytes)
      n.poke_eventloop()
    end
    send_refresh(chan, CSI .. '2J' .. CSI .. 'H')
    t.ok(api.nvim_buf_line_count(0) < 100)
    for _, bytes in ipairs({ CSI .. '?202', '6h' }) do
      api.nvim_chan_send(chan, bytes)
      n.poke_eventloop()
    end
    send_refresh(chan, table.concat(lines, '\r\n', 1, 40) .. '\r\n')
    t.ok(api.nvim_buf_line_count(0) < 100)
    api.nvim_chan_send(chan, table.concat(lines, '\r\n', 41) .. CSI .. '?2026')
    n.poke_eventloop()
    api.nvim_chan_send(chan, 'l')
    wait(35)
    eq({ 100, 4 }, api.nvim_win_get_cursor(0))
  end)

  t.it('retains the original row through consecutive resizes during a held replay', function()
    local screen, lines, chan, wait, replay = setup(50, 10)
    read_at(100)
    screen:try_resize(35, 8)
    wait(35)
    watch_requests()
    send_refresh(
      chan,
      CSI
        .. '3J'
        .. CSI
        .. '2J'
        .. CSI
        .. 'H'
        .. CSI
        .. '?2026h'
        .. table.concat(lines, '\r\n', 1, 40)
        .. '\r\n'
    )
    t.ok(api.nvim_buf_line_count(0) < 100)
    screen:try_resize(30, 6)
    send_refresh(chan, table.concat(lines, '\r\n', 41, 70) .. '\r\n')
    t.ok(api.nvim_buf_line_count(0) < 100)
    api.nvim_chan_send(chan, table.concat(lines, '\r\n', 71) .. CSI .. '?2026l')
    wait(30)
    eq({ 100, 4 }, api.nvim_win_get_cursor(0))
    table.insert(lines, 20, 'second resize response')
    replay()
    wait(30)
    eq({ 100, 4 }, api.nvim_win_get_cursor(0))
    table.insert(lines, 20, 'independent ED3')
    replay()
    wait(30)
    eq({ 101, 4 }, api.nvim_win_get_cursor(0))
  end)

  t.it('clamps only the final overflow after an empty intermediate frame', function()
    local screen, lines, chan, wait = setup(50, 10)
    read_at(100)
    screen:try_resize(35, 8)
    wait(35)
    watch_requests()
    send_refresh(chan, CSI .. '3J' .. CSI .. '2J' .. CSI .. 'H')
    t.ok(api.nvim_buf_line_count(0) < 100)
    for row = #lines, 61, -1 do
      lines[row] = nil
    end
    api.nvim_chan_send(chan, CSI .. '?2026h' .. table.concat(lines, '\r\n') .. CSI .. '?2026l')
    wait(35)
    eq(api.nvim_buf_line_count(0), api.nvim_win_get_cursor(0)[1])
    eq(8, n.fn.winline())
    api.nvim_chan_send(chan, '\r\nindependent output')
    t.retry(nil, nil, function()
      eq('independent output', api.nvim_buf_get_lines(0, -2, -1, false)[1])
    end)
    eq(api.nvim_buf_line_count(0), api.nvim_win_get_cursor(0)[1])
  end)

  t.it('yields to a user move during an empty resize frame', function()
    local screen, lines, chan, wait = setup(50, 10)
    read_at(100)
    screen:try_resize(35, 8)
    wait(35)
    watch_requests()
    send_refresh(chan, CSI .. '3J' .. CSI .. '2J' .. CSI .. 'H' .. CSI .. '?2026h')
    t.ok(api.nvim_buf_line_count(0) < 100)
    read_at(1, 0)
    api.nvim_chan_send(chan, table.concat(lines, '\r\n') .. CSI .. '?2026l')
    wait(35)
    eq({ 1, 0 }, api.nvim_win_get_cursor(0))
  end)

  t.it('does not restore a resize reader after its window changes buffer', function()
    local screen, lines, chan, wait = setup(50, 10)
    local terminal = api.nvim_get_current_buf()
    read_at(100)
    screen:try_resize(35, 8)
    wait(35)
    watch_requests()
    send_refresh(chan, CSI .. '3J' .. CSI .. '2J' .. CSI .. 'H' .. CSI .. '?2026h')
    local other = api.nvim_create_buf(false, true)
    api.nvim_buf_set_lines(other, 0, -1, true, { 'one', 'two', 'three' })
    api.nvim_win_set_buf(0, other)
    api.nvim_win_set_cursor(0, { 2, 1 })
    api.nvim_chan_send(chan, table.concat(lines, '\r\n') .. CSI .. '?2026l')
    t.retry(nil, nil, function()
      t.ok(api.nvim_buf_line_count(terminal) > 100)
    end)
    eq(other, api.nvim_get_current_buf())
    eq({ 2, 1 }, api.nvim_win_get_cursor(0))
  end)

  t.it('keeps separate rows for two resized windows through clear outside sync', function()
    local screen, lines, chan, wait = setup(50, 10)
    local normal = api.nvim_get_current_win()
    local floating = api.nvim_open_win(0, false, {
      relative = 'editor',
      row = 0,
      col = 0,
      width = 30,
      height = 5,
      style = 'minimal',
    })
    api.nvim_win_set_cursor(normal, { 100, 4 })
    api.nvim_win_set_cursor(floating, { 120, 4 })
    api.nvim_win_set_width(floating, 25)
    screen:try_resize(35, 8)
    wait(35)
    watch_requests()
    send_refresh(chan, CSI .. '3J' .. CSI .. '2J' .. CSI .. 'H')
    t.ok(api.nvim_buf_line_count(0) < 100)
    api.nvim_chan_send(chan, CSI .. '?2026h' .. table.concat(lines, '\r\n') .. CSI .. '?2026l')
    wait(35)
    eq({ 100, 4 }, api.nvim_win_get_cursor(normal))
    eq({ 120, 4 }, api.nvim_win_get_cursor(floating))
  end)

  t.it('ends an unheld resize replay before the next independent ED3', function()
    local screen, lines, chan, wait, replay = setup(50, 10)
    read_at(100)
    screen:try_resize(35, 8)
    wait(35)
    table.insert(lines, 20, 'unheld resize response')
    api.nvim_chan_send(
      chan,
      CSI .. '3J' .. CSI .. '2J' .. CSI .. 'H' .. table.concat(lines, '\r\n')
    )
    wait(35)
    eq({ 100, 4 }, api.nvim_win_get_cursor(0))
    table.insert(lines, 20, 'independent ED3')
    replay()
    wait(35)
    eq({ 101, 4 }, api.nvim_win_get_cursor(0))
  end)
  t.it('does not use a pre-clear completed frame to finish the resize', function()
    local screen, lines, chan, wait, replay = setup(50, 10)
    read_at(100)
    screen:try_resize(35, 8)
    wait(35)
    watch_requests()
    send_refresh(
      chan,
      CSI .. '?2026h' .. CSI .. '?2026l' .. CSI .. '3J' .. CSI .. '2J' .. CSI .. 'H'
    )
    t.ok(api.nvim_buf_line_count(0) < 100)
    table.insert(lines, 20, 'resize response')
    api.nvim_chan_send(chan, CSI .. '?2026h' .. table.concat(lines, '\r\n') .. CSI .. '?2026l')
    wait(35)
    eq({ 100, 4 }, api.nvim_win_get_cursor(0))
    table.insert(lines, 20, 'independent ED3')
    replay()
    wait(35)
    eq({ 101, 4 }, api.nvim_win_get_cursor(0))
  end)

  t.it('retains the original row through a completed empty resize frame', function()
    local screen, lines, chan, wait = setup(50, 10)
    read_at(100)
    screen:try_resize(35, 8)
    wait(35)
    watch_requests()
    api.nvim_chan_send(
      chan,
      CSI .. '?2026h' .. CSI .. '3J' .. CSI .. '2J' .. CSI .. 'H' .. CSI .. '?2026l'
    )
    t.retry(nil, nil, function()
      t.ok(api.nvim_buf_line_count(0) < 100)
    end)
    eq(api.nvim_buf_line_count(0), api.nvim_win_get_cursor(0)[1])
    eq(8, n.fn.winline())
    api.nvim_chan_send(chan, table.concat(lines, '\r\n'))
    wait(35)
    eq({ 100, 4 }, api.nvim_win_get_cursor(0))
  end)
  t.it('yields when Terminal mode is entered without moving the clipped cursor', function()
    local screen, lines, chan, wait, replay = setup(50, 10)
    lines[201] = ''
    replay()
    wait(50)
    read_at(100, 0)
    screen:try_resize(35, 8)
    wait(35)
    watch_requests()
    send_refresh(chan, CSI .. '3J')
    local clipped = api.nvim_win_get_cursor(0)
    n.feed('i')
    eq('t', api.nvim_get_mode().mode)
    n.feed('<C-\\><C-N>')
    eq('nt', api.nvim_get_mode().mode)
    eq(clipped, api.nvim_win_get_cursor(0))
    replay()
    wait(35)
    eq(api.nvim_buf_line_count(0), api.nvim_win_get_cursor(0)[1])
  end)
  t.it('keeps the row when ED3 precedes a completed empty input frame', function()
    local screen, lines, chan, wait, replay = setup(50, 10)
    read_at(100)
    screen:try_resize(35, 8)
    wait(35)
    watch_requests()
    send_refresh(
      chan,
      CSI .. '2J' .. CSI .. '3J' .. CSI .. 'H' .. CSI .. '?2026h' .. CSI .. '?2026l'
    )
    eq(api.nvim_buf_line_count(0), api.nvim_win_get_cursor(0)[1])
    eq(8, n.fn.winline())
    table.insert(lines, 20, 'resize response')
    api.nvim_chan_send(chan, CSI .. '?2026h' .. table.concat(lines, '\r\n') .. CSI .. '?2026l')
    wait(35)
    eq({ 100, 4 }, api.nvim_win_get_cursor(0))
    table.insert(lines, 20, 'independent ED3')
    replay()
    wait(35)
    eq({ 101, 4 }, api.nvim_win_get_cursor(0))
  end)
  t.it('keeps ordinary tail following for unheld output after pure resize', function()
    local screen, _, chan, wait = setup(50, 10)
    local last = api.nvim_buf_line_count(0)
    read_at(last, 0)
    screen:try_resize(50, 8)
    wait(50)
    eq({ last, 0 }, api.nvim_win_get_cursor(0))
    api.nvim_chan_send(chan, '\r\nindependent output')
    t.retry(nil, nil, function()
      eq(last + 1, api.nvim_buf_line_count(0))
    end)
    eq({ last + 1, 0 }, api.nvim_win_get_cursor(0))
  end)

  t.it('Terminal mode resizes a held native screen immediately', function()
    local screen, _, chan, wait = setup(50, 10)
    n.feed('i')
    eq('t', api.nvim_get_mode().mode)
    watch_requests()
    send_refresh(chan, CSI .. '?2026h')
    screen:try_resize(35, 8)
    wait(35)
    eq('t', api.nvim_get_mode().mode)
    api.nvim_chan_send(chan, CSI .. '?2026l')
  end)
end)
