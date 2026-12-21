local t = require('test.testutil')
local n = require('test.functional.testnvim')()
local Screen = require('test.functional.ui.screen')

local describe, it, eq = t.describe, t.it, t.eq
local api = n.api
local CSI = '\027['

local function new_lines()
  local lines = {}
  for i = 1, 201 do
    lines[i] = ('row %06d'):format(i)
  end
  return lines
end

-- These wrap fixtures are ASCII; character-width reflow is covered in
-- reading_anchor_spec.lua. Here the returned coordinates are logical bytes.
local function physical_lines(lines)
  local rows = {}
  for _, line in ipairs(lines) do
    if line == '' then
      rows[#rows + 1] = ''
    end
    for col = 1, #line, 50 do
      rows[#rows + 1] = line:sub(col, col + 49)
    end
  end
  return rows
end

local function position_after(terminal, original, edits, cursor)
  n.clear()
  n.command('set laststatus=0 cmdheight=0 scrolloff=0')
  Screen.new(50, 10)
  local lines = { unpack(original) }
  local function wait_lines()
    local rows = physical_lines(lines)
    t.retry(nil, nil, function()
      eq(rows, api.nvim_buf_get_lines(0, 0, #rows, true))
    end)
  end
  local channel
  if terminal then
    channel = api.nvim_open_term(0, {})
    api.nvim_chan_send(channel, table.concat(lines, '\r\n'))
    wait_lines()
  else
    api.nvim_buf_set_lines(0, 0, -1, true, lines)
  end
  cursor = cursor or { 100, 4 }
  local initial = cursor
  if terminal then
    local row = 1
    for i = 1, cursor[1] - 1 do
      row = row + math.max(1, math.ceil(#original[i] / 50))
    end
    initial = { row + math.floor(cursor[2] / 50), cursor[2] % 50 }
  end
  api.nvim_win_set_cursor(0, initial)
  n.command('normal! zz')
  for _, edit in ipairs(edits) do
    if not terminal then
      api.nvim_buf_set_lines(0, edit[1], edit[2], true, edit[3])
    end
    for _ = edit[1] + 1, edit[2] do
      table.remove(lines, edit[1] + 1)
    end
    for i = #edit[3], 1, -1 do
      table.insert(lines, edit[1] + 1, edit[3][i])
    end
  end
  if terminal then
    api.nvim_chan_send(
      channel,
      CSI .. '?2026h' .. CSI .. '3J' .. CSI .. 'H' .. table.concat(lines, '\r\n') .. CSI .. '?2026l'
    )
    wait_lines()
  end
  local result = api.nvim_win_get_cursor(0)
  if terminal then
    local first = 1
    for i, line in ipairs(lines) do
      local count = math.max(1, math.ceil(#line / 50))
      if result[1] < first + count then
        return { i, (result[1] - first) * 50 + result[2] }
      end
      first = first + count
    end
  end
  return result
end

describe('terminal reliable replacement ranges', function()
  local cases = {
    {
      'a replaced reading line shifted by an earlier insertion',
      {
        { 99, 100, { 'replacement' } },
        { 49, 49, { 'inserted' } },
      },
    },
    {
      'a replaced reading line shifted by earlier deletions',
      {
        { 99, 100, { 'replacement' } },
        { 49, 52, {} },
      },
    },
    {
      'a deleted reading line shifted by an earlier insertion',
      {
        { 99, 100, {} },
        { 49, 49, { 'inserted' } },
      },
    },
    {
      'a deleted reading line shifted by earlier deletions',
      {
        { 99, 100, {} },
        { 49, 52, {} },
      },
    },
  }
  for _, case in ipairs(cases) do
    it('matches ordinary buffer location for ' .. case[1], function()
      local lines = new_lines()
      eq(position_after(false, lines, case[2]), position_after(true, lines, case[2]))
    end)
  end

  for _, boundary in ipairs({ 99, 101 }) do
    it('keeps the old row if boundary ' .. boundary .. ' is ambiguous', function()
      local lines = new_lines()
      lines[150] = lines[boundary]
      eq(
        { 100, 4 },
        position_after(true, lines, {
          { 99, 100, { 'replacement' } },
          { 49, 49, { 'inserted' } },
        })
      )
    end)
  end

  for _, replacement in ipairs({ { ('b'):rep(150) }, {} }) do
    it('preserves the logical byte column of a replaced or deleted soft-wrapped line', function()
      local lines = new_lines()
      lines[100] = ('a'):rep(120)
      local edits = { { 99, 100, replacement }, { 49, 49, { 'inserted' } } }
      eq(
        position_after(false, lines, edits, { 100, 74 }),
        position_after(true, lines, edits, { 100, 74 })
      )
    end)
  end

  for _, replacement in ipairs({ '', '中中中' }) do
    it('clamps the mapped column to a valid character on a short replacement', function()
      local lines = new_lines()
      local edits = { { 99, 100, { replacement } }, { 49, 49, { 'inserted' } } }
      eq(position_after(false, lines, edits), position_after(true, lines, edits))
    end)
  end

  it('does not interpolate a replacement with several possible new lines', function()
    eq(
      { 100, 4 },
      position_after(true, new_lines(), {
        { 99, 100, { 'first replacement', 'second replacement' } },
        { 49, 49, { 'inserted' } },
      })
    )
  end)

  it('does not infer a range from reversed boundaries', function()
    local lines = new_lines()
    local edits = {
      { 98, 101, { lines[101], 'replacement', lines[99] } },
      { 49, 49, { 'inserted' } },
    }
    eq({ 100, 4 }, position_after(true, lines, edits))
  end)
end)
