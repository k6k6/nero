local t = require('test.testutil')
local n = require('test.functional.testnvim')()
local Screen = require('test.functional.ui.screen')

local describe, it, before_each = t.describe, t.it, t.before_each
local api, eq, exec_lua = n.api, t.eq, n.exec_lua

describe(':terminal libghostty-vt backend', function()
  local screen

  before_each(function()
    n.clear()
    n.command('set laststatus=0 cmdheight=0')
    screen = Screen.new(30, 6)
  end)

  local function expect_lines(lines)
    screen:expect(function()
      eq(lines, api.nvim_buf_get_lines(0, 0, #lines, true))
    end)
  end

  it('renders text and cursor-addressed edits into the terminal buffer', function()
    local chan = api.nvim_open_term(0, { force_crlf = false })
    api.nvim_chan_send(chan, 'first\r\nsecond\027[1;1HF')
    expect_lines({ 'First', 'second' })
  end)

  it('shows the initial cursor when entering terminal mode', function()
    n.command('set noshowmode')
    api.nvim_open_term(0, {})
    n.feed('i')
    screen:expect({
      grid = [[
        ^                              |
                                      |*5
      ]],
      mode = 'terminal',
    })
  end)

  it('retains split UTF-8 and combining characters', function()
    local chan = api.nvim_open_term(0, { force_crlf = false })
    exec_lua(function(id)
      local text = '中文 é!'
      for i = 1, #text do
        vim.api.nvim_chan_send(id, text:sub(i, i))
      end
    end, chan)
    expect_lines({ '中文 é!' })
  end)

  it('truncates oversized graphemes at the existing editor limit', function()
    local chan = api.nvim_open_term(0, {})
    local combining = ('a̳'):sub(2)
    api.nvim_chan_send(chan, 'a' .. combining:rep(20) .. '!')
    expect_lines({ 'a' .. combining:rep(15) .. '!' })
  end)

  it('restores the primary screen after leaving the alternate screen', function()
    local chan = api.nvim_open_term(0, {})
    api.nvim_chan_send(chan, 'primary')
    expect_lines({ 'primary' })
    api.nvim_chan_send(chan, '\027[?1049h\027[Halternate')
    expect_lines({ 'alternate' })
    api.nvim_chan_send(chan, '\027[?1049l')
    expect_lines({ 'primary' })
  end)

  it('maps truecolor and bold cell attributes to editor highlights', function()
    screen:set_default_attr_ids({
      [1] = { foreground = 0x123456, background = 0x654321, bold = true },
    })
    local chan = api.nvim_open_term(0, {})
    api.nvim_chan_send(chan, 'x \027[1;38;2;18;52;86;48;2;101;67;33mcolor\027[0m')
    screen:expect({ any = vim.pesc('{1:color}') })
    eq('x color', api.nvim_buf_get_lines(0, 0, 1, true)[1])
  end)

  it('uses Ghostty default ANSI, color cube, and grayscale palette', function()
    screen:set_default_attr_ids({
      [1] = { foreground = 0xcc6666, fg_indexed = true },
      [2] = { foreground = 0xe7c547, fg_indexed = true },
      [3] = { foreground = 0x5f5f5f, fg_indexed = true },
      [4] = { foreground = 0x121212, fg_indexed = true },
    })
    local chan = api.nvim_open_term(0, {})
    api.nvim_chan_send(
      chan,
      'x \027[31mred\027[93mbright\027[38;5;59mcube\027[38;5;233mgray\027[0m'
    )
    screen:expect({ any = vim.pesc('{1:red}{2:bright}{3:cube}{4:gray}') })
  end)

  it('encodes application cursor keys using the terminal mode', function()
    local chan = exec_lua(function()
      _G.ghostty_input = ''
      return vim.api.nvim_open_term(0, {
        on_input = function(_, _, _, data)
          _G.ghostty_input = _G.ghostty_input .. data
        end,
      })
    end)
    api.nvim_chan_send(chan, '\027[?1h')
    n.feed('i<Up>')
    eq('\027OA', exec_lua('return _G.ghostty_input'))
    api.nvim_chan_send(chan, '\027[?1l')
    n.feed('<Down>')
    eq('\027OA\027[B', exec_lua('return _G.ghostty_input'))
  end)

  it('encodes Ctrl-[ as an escape byte', function()
    exec_lua(function()
      _G.ghostty_input = ''
      vim.api.nvim_open_term(0, {
        on_input = function(_, _, _, data)
          _G.ghostty_input = _G.ghostty_input .. data
        end,
      })
    end)
    n.feed('i')
    exec_lua(function()
      -- Preserve the modifier instead of simplifying Ctrl-[ to ESC before
      -- the backend sees it.
      local key = vim.api.nvim_replace_termcodes('<*C-[>', true, false, true)
      vim.api.nvim_feedkeys(key, 't', false)
    end)
    n.poke_eventloop()
    eq('\027', exec_lua('return _G.ghostty_input'))
  end)

  it('allows an on_input response callback to reenter the same terminal', function()
    local chan = exec_lua(function()
      _G.ghostty_reply = ''
      local id
      id = vim.api.nvim_open_term(0, {
        on_input = function(_, _, _, data)
          _G.ghostty_reply = _G.ghostty_reply .. data
          vim.api.nvim_chan_send(id, '!')
        end,
      })
      return id
    end)
    api.nvim_chan_send(chan, 'hello\027[6n')
    eq('\027[1;6R', exec_lua('return _G.ghostty_reply'))
    expect_lines({ 'hello!' })
  end)

  it('updates terminal dimensions after the editor window is resized', function()
    local chan = exec_lua(function()
      _G.ghostty_reply = ''
      return vim.api.nvim_open_term(0, {
        on_input = function(_, _, _, data)
          _G.ghostty_reply = _G.ghostty_reply .. data
        end,
      })
    end)
    screen:try_resize(40, 8)
    screen:expect(function()
      eq(api.nvim_win_get_height(0), api.nvim_buf_line_count(0))
      eq(40, api.nvim_win_get_width(0))
    end)
    api.nvim_chan_send(chan, '\027[999;999H\027[6n')
    eq(
      ('\027[%d;%dR'):format(api.nvim_win_get_height(0), api.nvim_win_get_width(0)),
      exec_lua('return _G.ghostty_reply')
    )
  end)

  it('preserves recognized OSC TermRequest boundaries and permits callback reentry', function()
    exec_lua(function()
      _G.ghostty_requests = {}
      local id = vim.api.nvim_open_term(0, {})
      vim.api.nvim_create_autocmd('TermRequest', {
        buffer = 0,
        callback = function(ev)
          table.insert(_G.ghostty_requests, ev.data)
          vim.api.nvim_chan_send(id, 'R')
        end,
      })
      vim.api.nvim_chan_send(id, 'abc')
      -- Both protocols are understood by Ghostty; its unknown-sequence
      -- callback alone cannot supply these events. Split every byte,
      -- including the ESC and backslash of the ST terminator.
      local sequences = '\027]2;title\007\027]133;D\027\\'
      for i = 1, #sequences do
        vim.api.nvim_chan_send(id, sequences:sub(i, i))
      end
    end)
    eq({
      { sequence = '\027]2;title', terminator = '\007', cursor = { 1, 3 } },
      { sequence = '\027]133;D', terminator = '\027\\', cursor = { 1, 3 } },
    }, exec_lua('return _G.ghostty_requests'))
    eq('title', api.nvim_buf_get_var(0, 'term_title'))
    expect_lines({ 'abcRR' })
  end)

  it('reports editor XTVERSION instead of libghostty default', function()
    local chan = exec_lua(function()
      _G.ghostty_reply = ''
      return vim.api.nvim_open_term(0, {
        on_input = function(_, _, _, data)
          _G.ghostty_reply = _G.ghostty_reply .. data
        end,
      })
    end)
    api.nvim_chan_send(chan, '\027[>q')
    local reply = exec_lua('return _G.ghostty_reply')
    t.matches('^\027P>|Neovim %d+%.%d+%.%d+.*\027\\$', reply)
    eq(nil, reply:lower():find('ghostty', 1, true))
  end)
end)
