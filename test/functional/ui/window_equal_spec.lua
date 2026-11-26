local t = require('test.testutil')
local n = require('test.functional.testnvim')()
local Screen = require('test.functional.ui.screen')

local describe, it, before_each = t.describe, t.it, t.before_each
local api, command, eq = n.api, n.command, t.eq

describe('window equalization without horizontal separators', function()
  local function heights()
    local result = {}
    for _, win in ipairs(api.nvim_tabpage_list_wins(0)) do
      result[#result + 1] = n.fn.winheight(win)
    end
    return result
  end

  local function widths()
    local result = {}
    for _, win in ipairs(api.nvim_tabpage_list_wins(0)) do
      result[#result + 1] = api.nvim_win_get_width(win)
    end
    return result
  end

  before_each(function()
    n.clear()
    Screen.new(80, 24)
    command('set laststatus=4 noequalalways winheight=1 winwidth=1')
  end)

  for _, winbar in ipairs({ '', 'bar' }) do
    for _, minimum in ipairs({ 0, 1, 2 }) do
      it(('balances heights with winbar=%s and winminheight=%d'):format(winbar, minimum), function()
        api.nvim_set_option_value('winbar', winbar, {})
        api.nvim_set_option_value('winheight', math.max(1, minimum), {})
        api.nvim_set_option_value('winminheight', minimum, {})
        command('split | split | resize 3 | wincmd =')
        local expected = winbar == '' and { 8, 8, 7 } or { 7, 7, 6 }
        eq(expected, heights())
        command('wincmd =')
        eq(expected, heights())
        local row = 1
        for _, win in ipairs(n.fn.getwininfo()) do
          eq(row, win.winrow)
          eq(0, win.status_height)
          row = row + win.height + win.winbar
        end
        eq(24, row)
      end)
    end
  end

  it('balances nested rows and columns independently', function()
    command('vsplit | split | split | wincmd l | split | resize 3 | wincmd =')
    eq({ 8, 8, 7, 12, 11 }, heights())
    eq({ 39, 39, 39, 40, 40 }, widths())
    local positions = {}
    for _, win in ipairs(api.nvim_tabpage_list_wins(0)) do
      positions[#positions + 1] = api.nvim_win_get_position(win)
    end
    eq({ { 0, 0 }, { 8, 0 }, { 16, 0 }, { 0, 40 }, { 12, 40 } }, positions)
  end)

  it('counts the tallest stack in a row of nested windows', function()
    command('split | vsplit | split | resize 3 | wincmd =')
    eq({ 8, 8, 16, 7 }, heights())
    eq({ 40, 40, 39, 80 }, widths())
  end)

  for _, current in ipairs({ false, true }) do
    it(
      'retains a fixed height ' .. (current and 'in the current window' or 'in another window'),
      function()
        command('split | split')
        local middle = api.nvim_tabpage_list_wins(0)[2]
        api.nvim_win_set_height(middle, 4)
        api.nvim_set_option_value('winfixheight', true, { win = middle })
        if current then
          api.nvim_set_current_win(middle)
        end
        command('wincmd =')
        eq({ 10, 4, 9 }, heights())
      end
    )
  end

  it('retains the preferred height of the current window', function()
    command('split | set winheight=15 | wincmd =')
    eq({ 15, 8 }, heights())
  end)

  it('accounts for a winbar in only one window', function()
    command('split | split | setlocal winbar=bar | wincmd =')
    eq({ 8, 7, 7 }, heights())
    command('wincmd b | wincmd =')
    eq({ 7, 7, 8 }, heights())
  end)

  it('honors horizontal and vertical command modifiers', function()
    command('vsplit | split | resize 3 | vertical resize 20')
    local before = heights()
    command('horizontal wincmd =')
    eq(before, heights())
    eq({ 40, 40, 39 }, widths())
    command('vertical resize 20')
    before = widths()
    command('vertical wincmd =')
    eq({ 12, 11, 23 }, heights())
    eq(before, widths())
  end)

  it('equalizes after changing statusline modes and closing a window', function()
    command('set laststatus=2 | split | split | set laststatus=4 | wincmd =')
    eq({ 8, 8, 7 }, heights())
    command('set equalalways | close')
    eq({ 12, 11 }, heights())
  end)
end)
