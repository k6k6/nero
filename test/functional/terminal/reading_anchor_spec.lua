local t = require('test.testutil')
local n = require('test.functional.testnvim')()
local Screen = require('test.functional.ui.screen')

local describe, it, before_each = t.describe, t.it, t.before_each
local api, eq = n.api, t.eq
local CSI = '\027['

describe('terminal content reading anchors', function()
  local screen, chan, buf, lines

  local function wait_lines(expected)
    t.retry(nil, nil, function()
      eq(expected, api.nvim_buf_get_lines(buf, 0, -1, true))
    end)
  end

  local function replay(text)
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
        .. table.concat(text, '\r\n')
        .. CSI
        .. '?2026l'
    )
    n.poke_eventloop()
  end

  local function read_at(row, col)
    api.nvim_win_set_cursor(0, { row, col or 4 })
    n.fn.winrestview({ topline = row - 3 })
    n.command('redraw')
  end

  local function cursor_text()
    local cursor = api.nvim_win_get_cursor(0)
    local text = api.nvim_buf_get_lines(buf, cursor[1] - 1, cursor[1], true)[1]
    return text:sub(cursor[2] + 1)
  end

  before_each(function()
    n.clear()
    n.command('set laststatus=0 cmdheight=0 noshowmode nostartofline scrollback=10000')
    screen = Screen.new(50, 10)
    buf = api.nvim_get_current_buf()
    chan = api.nvim_open_term(buf, { force_crlf = false })
    lines = {}
    for row = 1, 201 do
      lines[row] = ('row %06d'):format(row)
    end
    replay(lines)
    wait_lines(lines)
    read_at(100)
  end)

  it('follows unique content across inserted and deleted earlier rows', function()
    table.insert(lines, 50, 'inserted one')
    table.insert(lines, 51, 'inserted two')
    replay(lines)
    wait_lines(lines)
    eq({ 102, 4 }, api.nvim_win_get_cursor(0))
    eq(99, n.fn.winsaveview().topline)
    for _ = 1, 5 do
      table.remove(lines, 50)
    end
    replay(lines)
    wait_lines(lines)
    eq({ 97, 4 }, api.nvim_win_get_cursor(0))
    eq(94, n.fn.winsaveview().topline)
  end)

  it('finds content beyond the local search range', function()
    for _ = 1, 150 do
      table.insert(lines, 1, 'new prefix')
    end
    replay(lines)
    wait_lines(lines)
    eq({ 250, 4 }, api.nvim_win_get_cursor(0))
  end)

  it('does not pick a local occurrence when the context also exists far away', function()
    lines[180], lines[181], lines[182] = lines[99], lines[100], lines[101]
    table.insert(lines, 50, 'inserted')
    replay(lines)
    wait_lines(lines)
    eq({ 100, 4 }, api.nvim_win_get_cursor(0))
  end)

  it('uses neighboring content to distinguish repeated cursor rows', function()
    lines[150] = lines[100]
    replay(lines)
    wait_lines(lines)
    read_at(100)
    table.insert(lines, 50, 'inserted')
    replay(lines)
    wait_lines(lines)
    eq({ 101, 4 }, api.nvim_win_get_cursor(0))
  end)

  it('falls back to the old row when the reading content disappears', function()
    lines[100] = 'replacement'
    table.insert(lines, 50, 'inserted')
    replay(lines)
    wait_lines(lines)
    eq({ 100, 4 }, api.nvim_win_get_cursor(0))
  end)

  it('follows a hidden buffer reading position', function()
    n.command('enew')
    table.insert(lines, 50, 'inserted')
    replay(lines)
    wait_lines(lines)
    n.feed('<C-^>')
    eq({ 101, 4 }, api.nvim_win_get_cursor(0))
  end)

  it('keeps each window on its own content', function()
    n.command('split')
    local first = api.nvim_get_current_win()
    read_at(100)
    n.command('wincmd w')
    local second = api.nvim_get_current_win()
    read_at(120)
    table.insert(lines, 50, 'inserted')
    replay(lines)
    wait_lines(lines)
    eq({ 101, 4 }, api.nvim_win_get_cursor(first))
    eq({ 121, 4 }, api.nvim_win_get_cursor(second))
  end)

  for _, size in ipairs({ { 35, 10 }, { 50, 6 }, { 65, 14 } }) do
    it(
      ('follows a wrapped character across resize to %dx%d and replay'):format(unpack(size)),
      function()
        lines[100] = 'a unique paragraph with BEFORE-X-after and a long continuation to wrap'
        replay(lines)
        n.poke_eventloop()
        read_at(100, 31)
        eq('X', cursor_text():sub(1, 1))
        screen:try_resize(unpack(size))
        n.poke_eventloop()
        eq('X', cursor_text():sub(1, 1))
        table.insert(lines, 50, 'inserted after resize')
        replay(lines)
        n.poke_eventloop()
        eq('X', cursor_text():sub(1, 1))
      end
    )
  end

  it('follows wide and combining characters when wrapped content is replayed', function()
    lines[100] = 'unique prefix ' .. ('界é'):rep(12) .. ' unique suffix'
    replay(lines)
    n.poke_eventloop()
    read_at(100, 14)
    eq('界', cursor_text():sub(1, 3))
    screen:try_resize(35, 8)
    n.poke_eventloop()
    table.insert(lines, 50, 'inserted')
    replay(lines)
    n.poke_eventloop()
    eq('界', cursor_text():sub(1, 3))
  end)

  it('keeps content through split creation and closure', function()
    lines[100] = 'a unique paragraph with BEFORE-X-after and a long continuation to wrap'
    replay(lines)
    n.poke_eventloop()
    read_at(100, 31)
    n.command('vsplit')
    n.poke_eventloop()
    eq('X', cursor_text():sub(1, 1))
    n.command('close')
    n.poke_eventloop()
    eq('X', cursor_text():sub(1, 1))
    table.insert(lines, 50, 'inserted')
    replay(lines)
    n.poke_eventloop()
    eq('X', cursor_text():sub(1, 1))
  end)
  it('follows unique text even when both immediate neighbors change', function()
    lines[99], lines[101] = 'changed before', 'changed after'
    table.insert(lines, 100, 'inserted immediately before the reader')
    replay(lines)
    wait_lines(lines)
    eq({ 101, 4 }, api.nvim_win_get_cursor(0))
  end)

  it('keeps hard breaks distinct from soft wraps', function()
    lines[100] = 'unique hard line'
    replay(lines)
    wait_lines(lines)
    read_at(100, 7)
    lines[100] = 'unique hard line with additional content'
    table.insert(lines, 100, 'inserted')
    replay(lines)
    wait_lines(lines)
    eq({ 100, 7 }, api.nvim_win_get_cursor(0))
  end)

  it('resolves a resize and synchronized clear in the same refresh', function()
    lines[100] = 'a unique paragraph with BEFORE-X-after and a long continuation to wrap'
    replay(lines)
    n.poke_eventloop()
    read_at(100, 31)
    table.insert(lines, 50, 'inserted')
    n.exec_lua(
      function(id, text)
        vim.api.nvim_chan_send(id, text)
        vim.o.columns = 35
        vim.o.lines = 8
      end,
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
    eq('X', cursor_text():sub(1, 1))
  end)

  it('keeps a bounded anchor inside a very long logical paragraph', function()
    lines[100] = ('abcd'):rep(1500) .. 'UNIQUE-X-end' .. ('wxyz'):rep(1500)
    replay(lines)
    n.poke_eventloop()
    local all = api.nvim_buf_get_lines(buf, 0, -1, true)
    for row, text in ipairs(all) do
      local col = text:find('X-end', 1, true)
      if col then
        read_at(row, col - 1)
        break
      end
    end
    eq('X', cursor_text():sub(1, 1))
    screen:try_resize(35, 8)
    n.poke_eventloop()
    table.insert(lines, 50, 'inserted')
    replay(lines)
    n.poke_eventloop()
    eq('X', cursor_text():sub(1, 1))
  end)

  it('does not trust overwritten active-grid pins during a resize and replay', function()
    read_at(198, 4)
    table.insert(lines, 50, 'inserted')
    n.exec_lua(
      function(id, text)
        vim.api.nvim_chan_send(id, text)
        vim.o.lines = 14
      end,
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
    eq({ 199, 4 }, api.nvim_win_get_cursor(0))
  end)
  local function partial_replay(text)
    n.command('autocmd! nvim.terminal TermRequest')
    n.exec_lua([[vim.api.nvim_create_autocmd('TermRequest', { callback = function() end })]])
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
        .. table.concat(text, '\r\n', 1, 40)
        .. '\r\n\027]777;partial\007'
    )
    n.poke_eventloop()
    t.ok(api.nvim_buf_line_count(buf) < 100)
  end

  local function finish_replay(text)
    api.nvim_chan_send(chan, table.concat(text, '\r\n', 41) .. CSI .. '?2026l')
    n.poke_eventloop()
  end

  it('retains the anchor through forced TermRequest refreshes of a partial frame', function()
    table.insert(lines, 50, 'inserted')
    partial_replay(lines)
    finish_replay(lines)
    wait_lines(lines)
    eq({ 101, 4 }, api.nvim_win_get_cursor(0))
    eq(98, n.fn.winsaveview().topline)
  end)

  it('preserves a user cursor move between forced partial refreshes', function()
    table.insert(lines, 50, 'inserted')
    partial_replay(lines)
    read_at(3, 2)
    finish_replay(lines)
    wait_lines(lines)
    eq({ 3, 2 }, api.nvim_win_get_cursor(0))
  end)

  it('preserves a TermRequest callback cursor move in a held frame', function()
    n.command('autocmd! nvim.terminal TermRequest')
    n.exec_lua([[
      vim.api.nvim_create_autocmd('TermRequest', {
        callback = function() vim.api.nvim_win_set_cursor(0, { 3, 2 }) end,
      })
    ]])
    table.insert(lines, 50, 'inserted')
    partial_replay(lines)
    finish_replay(lines)
    wait_lines(lines)
    eq({ 3, 2 }, api.nvim_win_get_cursor(0))
  end)

  local code = "subprocess.run(['xdotool','key','--delay',str(delay),*keys],check=True)"
  local function application_wrap(text, width)
    local output = {}
    for _, line in ipairs(text) do
      for first = 1, #line, width - 3 do
        local chunk = line:sub(first, first + width - 4)
        output[#output + 1] = CSI .. '44m ' .. chunk .. (' '):rep(width - #chunk - 1) .. CSI .. '0m'
      end
    end
    return output
  end

  it('follows application hard rewrapping, padding and forced partial refreshes', function()
    lines[100] = code
    replay(lines)
    n.poke_eventloop()
    read_at(100, 8)
    local needle = cursor_text():sub(1, 16)
    screen:try_resize(35, 8)
    n.poke_eventloop()
    table.insert(lines, 50, 'inserted')
    local output = application_wrap(lines, 35)
    partial_replay(output)
    finish_replay(output)
    eq(needle, cursor_text():sub(1, 16))
    eq(9, api.nvim_win_get_cursor(0)[2])
    screen:try_resize(50, 10)
    n.poke_eventloop()
    replay(lines)
    n.poke_eventloop()
    eq(needle, cursor_text():sub(1, 16))
    eq(8, api.nvim_win_get_cursor(0)[2])
  end)

  it('does not guess between duplicate application-rewrapped content', function()
    lines[100] = code
    lines[149], lines[150], lines[151] = lines[99], lines[100], lines[101]
    replay(lines)
    n.poke_eventloop()
    read_at(100, 8)
    screen:try_resize(35, 8)
    n.poke_eventloop()
    local oldrow = api.nvim_win_get_cursor(0)[1]
    table.insert(lines, 50, 'inserted')
    local output = application_wrap(lines, 35)
    partial_replay(output)
    finish_replay(output)
    eq(oldrow, api.nvim_win_get_cursor(0)[1])
  end)

  it('follows topline content when lines inside the reading view rewrap', function()
    lines[98] = ('long text '):rep(12)
    replay(lines)
    n.poke_eventloop()
    eq({ 102, 4 }, api.nvim_win_get_cursor(0))
    eq(97, n.fn.winsaveview().topline)
  end)
end)
