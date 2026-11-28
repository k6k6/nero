local t = require('test.testutil')
local n = require('test.functional.testnvim')()
local Screen = require('test.functional.ui.screen')

local describe, it, before_each = t.describe, t.it, t.before_each
local api, eq = n.api, t.eq

describe(':terminal Ghostty width reflow', function()
  local screen, win, chan

  before_each(function()
    n.clear()
    t.skip(n.fn.has('ghostty-vt') == 0, 'requires a build with --features ghostty-vt')
    n.command('set laststatus=0 cmdheight=0 noshowmode scrollback=100')
    n.command('highlight NormalFloat guibg=NONE')
    screen = Screen.new(30, 8)
    win = api.nvim_open_win(api.nvim_create_buf(false, true), true, {
      relative = 'editor',
      row = 0,
      col = 0,
      width = 12,
      height = 4,
      style = 'minimal',
    })
    chan = n.exec_lua(function()
      _G.replies = ''
      return vim.api.nvim_open_term(0, {
        force_crlf = false,
        on_input = function(_, _, _, data)
          _G.replies = _G.replies .. data
        end,
      })
    end)
  end)

  local function expect_lines(lines)
    t.retry(nil, nil, function()
      eq(lines, api.nvim_buf_get_lines(0, 0, -1, true))
    end)
  end

  local function resize(width)
    api.nvim_win_set_config(win, { width = width })
    eq(width, api.nvim_win_get_width(win))
  end

  it('replaces wrapped history across the active boundary on repeated width changes', function()
    api.nvim_chan_send(chan, 'one\r\nabcdefghijklmnopqrstuvwx\r\nthree\r\nfour\r\n> ')
    local original = { 'one', 'abcdefghijkl', 'mnopqrstuvwx', 'three', 'four', '> ' }
    expect_lines(original)
    local ns = api.nvim_create_namespace('reflow')
    local mark = api.nvim_buf_set_extmark(0, ns, 0, 1, {})

    for _ = 1, 2 do
      resize(6)
      expect_lines({ 'one', 'abcdef', 'ghijkl', 'mnopqr', 'stuvwx', 'three', 'four', '> ' })
      resize(18)
      expect_lines({ 'one', 'abcdefghijklmnopqr', 'stuvwx', 'three', 'four', '> ' })
      resize(12)
      expect_lines(original)
    end
    eq({ 0, 1 }, api.nvim_buf_get_extmark_by_id(0, ns, mark, {}))
    api.nvim_chan_send(chan, '\027[6n')
    eq('\027[4;3R', n.exec_lua('return _G.replies'))
    api.nvim_chan_send(chan, 'X\r\nafter')
    expect_lines({ 'one', 'abcdefghijkl', 'mnopqrstuvwx', 'three', 'four', '> X', 'after' })
  end)

  it('reflows hard lines already entirely in history', function()
    api.nvim_chan_send(chan, 'one\r\nabcdefghij\r\nklmnopqrst\r\nend\r\nx\r\ny\r\n> ')
    expect_lines({ 'one', 'abcdefghij', 'klmnopqrst', 'end', 'x', 'y', '> ' })
    resize(6)
    expect_lines({ 'one', 'abcdef', 'ghij', 'klmnop', 'qrst', 'end', 'x', 'y', '> ' })
    resize(12)
    expect_lines({ 'one', 'abcdefghij', 'klmnopqrst', 'end', 'x', 'y', '> ' })
  end)

  it('keeps wide graphemes and their highlights when history is reflowed', function()
    screen:set_default_attr_ids({ [1] = { foreground = 0x123456 } })
    api.nvim_chan_send(
      chan,
      'one\r\n\027[38;2;18;52;86m' .. ('界é'):rep(8) .. '\027[0m\r\nx\r\ny\r\n> '
    )
    expect_lines({ 'one', ('界é'):rep(4), ('界é'):rep(4), 'x', 'y', '> ' })
    resize(6)
    expect_lines({
      'one',
      ('界é'):rep(2),
      ('界é'):rep(2),
      ('界é'):rep(2),
      ('界é'):rep(2),
      'x',
      'y',
      '> ',
    })
    n.command('normal! gg')
    screen:expect({ any = vim.pesc('{1:' .. ('界é'):rep(2) .. '}') })
    resize(12)
    expect_lines({ 'one', ('界é'):rep(4), ('界é'):rep(4), 'x', 'y', '> ' })
    screen:expect({ any = vim.pesc('{1:' .. ('界é'):rep(4) .. '}') })
  end)

  it('does not republish older history discarded by the editor limit', function()
    n.command('set scrollback=3')
    api.nvim_chan_send(
      chan,
      ('discarded\r\n'):rep(20) .. 'one\r\nabcdefghijklmnopqrstuvwx\r\nx\r\ny\r\n> '
    )
    expect_lines({ 'discarded', 'one', 'abcdefghijkl', 'mnopqrstuvwx', 'x', 'y', '> ' })
    resize(6)
    expect_lines({ 'abcdef', 'ghijkl', 'mnopqr', 'stuvwx', 'x', 'y', '> ' })
    resize(12)
    expect_lines({ 'abcdefghijkl', 'mnopqrstuvwx', 'x', 'y', '> ' })
  end)

  it('reflows a wide character whose trailing cell is at the new right edge', function()
    api.nvim_chan_send(chan, 'one\r\nabcd界\r\nx\r\ny\r\nz\r\n> ')
    expect_lines({ 'one', 'abcd界', 'x', 'y', 'z', '> ' })
    resize(5)
    expect_lines({ 'one', 'abcd', '界', 'x', 'y', 'z', '> ' })
    resize(12)
    expect_lines({ 'one', 'abcd界', 'x', 'y', 'z', '> ' })
  end)

  it('reflows history before it has been flushed into the editor buffer', function()
    n.exec_lua(function(id, window)
      vim.api.nvim_chan_send(id, 'one\r\nabcdefghijklmnopqrstuvwx\r\nx\r\ny\r\n> ')
      vim.api.nvim_win_set_config(window, { width = 6 })
      vim.api.nvim_win_set_config(window, { width = 18 })
      vim.api.nvim_win_set_config(window, { width = 12 })
    end, chan, win)
    expect_lines({ 'one', 'abcdefghijkl', 'mnopqrstuvwx', 'x', 'y', '> ' })
  end)

  it('restores the unchanged prefix when width and height grow together', function()
    api.nvim_chan_send(chan, 'one\r\ntwo\r\nabcdefghijklmnopqrstuvwx\r\nx\r\ny\r\n> ')
    expect_lines({ 'one', 'two', 'abcdefghijkl', 'mnopqrstuvwx', 'x', 'y', '> ' })
    api.nvim_win_set_config(win, { width = 24, height = 8 })
    expect_lines({ 'one', 'two', 'abcdefghijklmnopqrstuvwx', 'x', 'y', '> ', '', '' })
  end)

  it('synchronizes primary reflow while the alternate screen is displayed', function()
    t.skip(n.fn.has('ghostty-vt-compat') == 0, 'requires primary-history compatibility APIs')
    api.nvim_chan_send(chan, 'one\r\nabcdefghijklmnopqrstuvwx\r\nx\r\ny\r\n> ')
    expect_lines({ 'one', 'abcdefghijkl', 'mnopqrstuvwx', 'x', 'y', '> ' })
    api.nvim_chan_send(chan, '\027[?1049h\027[Halt')
    expect_lines({ 'one', 'abcdefghijkl', 'alt', '', '', '' })
    resize(6)
    expect_lines({ 'one', 'abcdef', 'ghijkl', 'mnopqr', 'alt', '', '', '' })
    api.nvim_chan_send(chan, '\027[?1049l')
    expect_lines({ 'one', 'abcdef', 'ghijkl', 'mnopqr', 'stuvwx', 'x', 'y', '> ' })
    resize(12)
    expect_lines({ 'one', 'abcdefghijkl', 'mnopqrstuvwx', 'x', 'y', '> ' })
  end)
end)
