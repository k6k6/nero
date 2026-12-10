local t = require('test.testutil')
local n = require('test.functional.testnvim')()

local describe, it = t.describe, t.it
local eq = t.eq

describe('c, I and A', function()
  local other = { 'o1 o2 o3 o4 o5 o6 o7 o8', 'p1', 'q1', 'r1' }

  -- Runs `keys` on "a1" to "d4" while an InsertLeave autocommand runs `cmd`.
  -- The window below shows `other` with 'formatoptions' "a", so formatting
  -- would change it. Returns the lines of the edited buffer and of the
  -- current buffer, and the last error.
  local function run(keys, cmd)
    n.clear()
    return n.exec_lua(function(k, c, o)
      local buf = vim.api.nvim_get_current_buf()
      vim.bo.bufhidden = 'hide'
      vim.api.nvim_buf_set_lines(buf, 0, -1, true, { 'a1', 'b2', 'c3', 'd4' })
      vim.cmd('belowright new')
      vim.bo.formatoptions = 'a'
      vim.bo.textwidth = 20
      vim.api.nvim_buf_set_lines(0, 0, -1, true, o)
      vim.cmd('wincmd p')
      vim.cmd('autocmd InsertLeave * ++once ' .. c)
      vim.api.nvim_feedkeys(vim.keycode(k), 'xt', false)
      return {
        vim.api.nvim_buf_get_lines(buf, 0, -1, true),
        vim.api.nvim_buf_get_lines(0, 0, -1, true),
        vim.v.errmsg,
      }
    end, keys, cmd, other)
  end

  it('leave a buffer that InsertLeave makes current unchanged', function()
    for _, case in ipairs({
      { 'cwX<Esc>', { 'X', 'b2', 'c3', 'd4' } },
      { 'VjIX<Esc>', { 'Xa1', 'b2', 'c3', 'd4' } },
      { '0l<C-v>2jcX<Esc>', { 'aX', 'b', 'c', 'd4' } },
      { '<C-v>2jIX<Esc>', { 'Xa1', 'b2', 'c3', 'd4' } },
      { '<C-v>2j$AX<Esc>', { 'a1X', 'b2', 'c3', 'd4' } },
    }) do
      local keys, edited = unpack(case)
      eq({ edited, other, '' }, run(keys, 'wincmd p'), keys)
    end
  end)

  it('report no error when InsertLeave hides the edited buffer', function()
    for _, case in ipairs({
      { '0l<C-v>2jcX<Esc>', { 'aX', 'b', 'c', 'd4' } },
      { '<C-v>2jIX<Esc>', { 'Xa1', 'b2', 'c3', 'd4' } },
      { '<C-v>2j$AX<Esc>', { 'a1X', 'b2', 'c3', 'd4' } },
    }) do
      local keys, edited = unpack(case)
      eq({ edited, { 'new' }, '' }, run(keys, 'enew | call setline(1, "new")'), keys)
    end
  end)

  it('repeat Visual-block text when InsertLeave changes only the window', function()
    for _, case in ipairs({
      { '0l<C-v>2jcX<Esc>', { 'aX', 'bX', 'cX', 'd4' } },
      { '<C-v>2jIX<Esc>', { 'Xa1', 'Xb2', 'Xc3', 'd4' } },
      { '<C-v>2j$AX<Esc>', { 'a1X', 'b2X', 'c3X', 'd4' } },
    }) do
      local keys, edited = unpack(case)
      eq({ edited, edited, '' }, run(keys, 'split'), keys)
    end
  end)
end)

describe('Visual-block c, I and A', function()
  local abcd = { 'a1', 'b2', 'c3', 'd4' }
  local abcde = { 'a1', 'b2', 'c3', 'd4', 'e5' }
  local l4 = { 'l1', 'l2', 'l3', 'l4' }
  local l5 = { 'l1', 'l2', 'l3', 'l4', 'l5' }
  local words = { 'one', 'two', 'three', 'four' }

  -- Types `keys` on `lines`. Returns the lines, the last error, and the
  -- lines after one undo.
  local function edit(lines, keys)
    n.clear()
    return n.exec_lua(function(l, k)
      vim.api.nvim_buf_set_lines(0, 0, -1, true, l)
      vim.cmd('let &undolevels = &undolevels')
      vim.api.nvim_feedkeys(vim.keycode(k), 'xt', false)
      local edited = vim.api.nvim_buf_get_lines(0, 0, -1, true)
      local errmsg = vim.v.errmsg
      vim.cmd('undo')
      return { edited, errmsg, vim.api.nvim_buf_get_lines(0, 0, -1, true) }
    end, lines, keys)
  end

  it('repeat only typed text, only in rows left in the block', function()
    for _, case in ipairs({
      { l4, 'G<C-v>ggC<Del>Z<Esc>', { 'Z', 'Z', 'Z' } },
      { l4, 'G<C-v>ggC<Del><Del><Del>Z<Esc>', { 'Z' } },
      { l5, '4G<C-v>ggCZ<Esc>', { 'Z', 'Z', 'Z', 'Z', 'l5' } },
      { l5, '4G<C-v>ggC<Del>Z<Esc>', { 'Z', 'Z', 'Z', 'l5' } },
      { l5, '4G<C-v>ggC<Del><Del>Z<Esc>', { 'Z', 'Z', 'l5' } },
      { l5, '4G<C-v>ggC<Del><Del><Del><Del>Z<Esc>', { 'Zl5' } },
      { abcde, '4G2|<C-v>1G2|C<Del>Z<Esc>', { 'aZb', 'cZ', 'dZ', 'e5' } },
      { words, 'gg<C-v>2j$A<Del>;<Esc>', { 'one;two', 'three;', 'four' } },
      { l5, '4G<C-v>gg$A<Del>Z<Esc>', { 'l1Zl2', 'l3Z', 'l4Z', 'l5' } },
      { { '', 'b2', 'c3', 'd4' }, 'gg<C-v>2jI<Del>X<Esc>', { 'Xb2', 'Xc3', 'd4' } },
      { abcd, '0l<C-v>2jcX<CR><BS>Y<Esc>', { 'aXY', 'bXY', 'cXY', 'd4' } },
    }) do
      local lines, keys, edited = unpack(case)
      eq({ edited, '', lines }, edit(lines, keys), keys)
    end
  end)

  it('repeat nothing after the first row is split or joined to the row above', function()
    for _, case in ipairs({
      { abcd, '0l<C-v>2jcX<CR>Y<Esc>', { 'aX', 'Y', 'b', 'c', 'd4' } },
      { { 'a1', 'b2', 'c3long', 'd4' }, '2G0<C-v>jc<BS>X<Esc>', { 'a1X2', '3long', 'd4' } },
    }) do
      local lines, keys, edited = unpack(case)
      eq({ edited, '', lines }, edit(lines, keys), keys)
    end
  end)

  it('repeat text only in rows of the block after a change in Insert mode', function()
    local set_lines = n.api.nvim_buf_set_lines
    local function set_text(row1, col1, row2, col2, text)
      return function()
        n.api.nvim_buf_set_text(0, row1, col1, row2, col2, text)
      end
    end
    local function lines(start, end_, replacement)
      return function()
        set_lines(0, start, end_, true, replacement)
      end
    end
    local top = { 'top', 'a1', 'b2', 'c3', 'd4' }
    for i, case in ipairs({
      { top, '2G0l<C-v>2jcX', lines(0, 1, {}), { 'aX', 'bX', 'cX', 'd4' } },
      { abcd, '0l<C-v>2jcX', lines(1, 2, {}), { 'aX', 'cX', 'd4' } },
      { abcd, '<C-v>2jIX', lines(1, 2, {}), { 'Xa1', 'Xc3', 'd4' } },
      { abcd, '<C-v>2j$AX', lines(1, 2, {}), { 'a1X', 'c3X', 'd4' } },
      { abcd, '0l<C-v>2jcX', lines(1, 3, {}), { 'aX', 'd4' } },
      { abcd, '0l<C-v>2jcX', lines(1, 1, { 'new' }), { 'aX', 'new', 'bX', 'cX', 'd4' } },
      { abcd, '<C-v>2jIX', lines(1, 1, { 'new' }), { 'Xa1', 'new', 'Xb2', 'Xc3', 'd4' } },
      { abcd, '<C-v>2j$AX', lines(2, 2, { 'new' }), { 'a1X', 'b2X', 'new', 'c3X', 'd4' } },
      { abcd, '0l<C-v>2jcX', lines(0, 0, { 'new' }), { 'new', 'aX', 'bX', 'cX', 'd4' } },
      -- A row added above a block that starts in column 0 looks like a split.
      { abcd, '<C-v>2jcX', lines(0, 0, { 'new' }), { 'new', 'X1', '2', '3', 'd4' } },
      { abcd, '0l<C-v>2jcX', lines(1, 3, { 'bc' }), { 'aX', 'bc', 'd4' } },
      { abcd, '0l<C-v>2jcX', set_text(1, 1, 2, 0, { '' }), { 'aX', 'bXc', 'd4' } },
      { abcd, '0l<C-v>2jcX', set_text(2, 1, 3, 0, { '' }), { 'aX', 'bX', 'cd4' } },
      {
        abcd,
        '0l<C-v>2jcX',
        function()
          n.command('3move 0')
        end,
        { 'cX', 'aX', 'bX', 'd4' },
      },
      {
        abcd,
        '0l<C-v>2jcX',
        function()
          n.command('2,3sort!')
        end,
        { 'aX', 'cX', 'bX', 'd4' },
      },
      {
        abcd,
        '<C-v>2jIX',
        function()
          set_lines(0, 0, 0, true, { 'new' })
          n.api.nvim_win_set_cursor(0, { 1, 0 })
        end,
        { 'new', 'Xa1', 'b2', 'c3', 'd4' },
      },
    }) do
      local before, keys, change, edited = unpack(case)
      n.clear()
      set_lines(0, 0, -1, true, before)
      n.command('let &undolevels = &undolevels')
      n.feed(keys)
      change()
      n.feed('<Esc>')
      local name = ('%s on %s, case %d'):format(keys, table.concat(before, ' '), i)
      eq(edited, n.api.nvim_buf_get_lines(0, 0, -1, true), name)
      eq('', n.api.nvim_get_vvar('errmsg'), name)
      n.command('undo')
      eq(before, n.api.nvim_buf_get_lines(0, 0, -1, true), name)
    end
  end)
end)
