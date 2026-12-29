local t = require('test.testutil')
local n = require('test.functional.testnvim')()

local describe, it, before_each, finally = t.describe, t.it, t.before_each, t.finally
local api, clear, eq, exec_lua, fn, retry = n.api, n.clear, t.eq, n.exec_lua, n.fn, t.retry
local is_os = t.is_os

describe('kitty graphics infrastructure', function()
  before_each(clear)

  it('propagates _nero_cell_size into terminal CSI 16t/14t and PTY winsize', function()
    local chan = exec_lua(function()
      _G.input_data = ''
      return vim.api.nvim_open_term(0, {
        on_input = function(_, _, _, data)
          _G.input_data = _G.input_data .. data
        end,
      })
    end)

    -- Without host cell pixel size, CSI 16t produces no reply.
    api.nvim_chan_send(chan, '\027[16t')
    eq('', exec_lua('return _G.input_data'))

    -- Attach a fake stdout_tty UI and send cell pixel dimensions.
    local pipe = n.new_pipename()
    fn.serverstart(pipe)
    local ui_sess = n.connect(pipe)
    finally(function()
      pcall(function()
        ui_sess:close()
      end)
    end)

    ui_sess:request('nvim_ui_attach', 40, 12, { ext_linegrid = true, stdout_tty = true })
    ui_sess:request('nvim_ui_term_event', '_nero_cell_size', { 9, 18 })

    local term = exec_lua(function()
      _G.input_data = ''
      vim.api.nvim_command('enew!')
      return vim.api.nvim_open_term(0, {
        on_input = function(_, _, _, data)
          _G.input_data = _G.input_data .. data
        end,
      })
    end)
    local win_w = api.nvim_win_get_width(0)
    local win_h = api.nvim_win_get_height(0)
    api.nvim_chan_send(term, '\027[16t\027[14t')
    eq(
      string.format('\027[6;18;9t\027[4;%d;%dt', win_h * 18, win_w * 9),
      exec_lua('return _G.input_data')
    )

    -- Update cell pixel size on the live terminal.
    exec_lua('_G.input_data = ""')
    ui_sess:request('nvim_ui_term_event', '_nero_cell_size', { 10, 20 })
    api.nvim_chan_send(term, '\027[16t')
    eq('\027[6;20;10t', exec_lua('return _G.input_data'))

    if not is_os('win') then
      api.nvim_command('enew!')
      local pty_buf = api.nvim_get_current_buf()
      local py_cmd = {
        'sh',
        '-c',
        "stty size; python3 -c \"import fcntl,termios,struct; r,c,x,y=struct.unpack('HHHH',fcntl.ioctl(0,termios.TIOCGWINSZ,b'\\x00'*8)); print(f'PX={r},{c},{x},{y}')\"",
      }
      if fn.executable('python3') == 1 then
        fn.jobstart(py_cmd, { term = true })
        retry(nil, 2000, function()
          local lines = table.concat(api.nvim_buf_get_lines(pty_buf, 0, -1, false), '\n')
          local r, c, x, y = lines:match('PX=(%d+),(%d+),(%d+),(%d+)')
          t.ok(r ~= nil, 'PX output', lines)
          eq(tonumber(c) * 10, tonumber(x))
          eq(tonumber(r) * 20, tonumber(y))
        end)
      end
    end
  end)

  it(
    'tracks _nero_kitty_graphics internally without altering UI metadata or TermResponse',
    function()
      local pipe = n.new_pipename()
      fn.serverstart(pipe)
      local ui_sess = n.connect(pipe)
      finally(function()
        pcall(function()
          ui_sess:close()
        end)
      end)

      exec_lua([[
      _G.termresponses = {}
      vim.api.nvim_create_autocmd('TermResponse', {
        callback = function(ev) table.insert(_G.termresponses, ev.data.sequence) end,
      })
    ]])

      ui_sess:request('nvim_ui_attach', 40, 12, { ext_linegrid = true, stdout_tty = true })
      local _, uis_before = ui_sess:request('nvim_list_uis')
      local features_before = exec_lua('return vim.g.termfeatures')

      ui_sess:request('nvim_ui_term_event', '_nero_kitty_graphics', { true, true })
      ui_sess:request('nvim_ui_term_event', '_nero_cell_size', { 8, 16 })

      local info = exec_lua('return require("nero").info()')
      eq(true, info.image_rendering)
      eq(true, info.ghostty.host_kitty_graphics)
      eq(true, info.ghostty.host_kitty_unicode_placeholders)
      eq(8, info.ghostty.cell_width_px)
      eq(16, info.ghostty.cell_height_px)

      local _, uis_after = ui_sess:request('nvim_list_uis')
      eq(uis_before, uis_after)
      eq(features_before, exec_lua('return vim.g.termfeatures'))
      eq({}, exec_lua('return _G.termresponses'))

      -- Detaching the UI resets aggregate host capabilities and cell size.
      ui_sess:request('nvim_ui_detach')
      local detached = exec_lua('return require("nero").info()')
      eq(false, detached.image_rendering)
      eq(false, detached.ghostty.host_kitty_graphics)
      eq(false, detached.ghostty.host_kitty_unicode_placeholders)
      eq(0, detached.ghostty.cell_width_px)
      eq(0, detached.ghostty.cell_height_px)
    end
  )

  it('encodes SGR-Pixels (1016) mouse events using host cell pixel size', function()
    local pipe = n.new_pipename()
    fn.serverstart(pipe)
    local ui_sess = n.connect(pipe)
    finally(function()
      pcall(function()
        ui_sess:close()
      end)
    end)

    ui_sess:request('nvim_ui_attach', 40, 12, { ext_linegrid = true, stdout_tty = true })
    ui_sess:request('nvim_ui_term_event', '_nero_cell_size', { 9, 18 })

    local term = exec_lua(function()
      _G.input_data = ''
      local id = vim.api.nvim_open_term(0, {
        on_input = function(_, _, _, data)
          _G.input_data = _G.input_data .. data
        end,
      })
      vim.cmd('startinsert')
      return id
    end)
    eq('t', exec_lua('return vim.fn.mode(1)'))

    api.nvim_chan_send(term, '\027[?1003h\027[?1006h\027[?1016h')

    exec_lua('_G.input_data = ""')
    api.nvim_input_mouse('left', 'press', '', 0, 3, 5)
    api.nvim_input_mouse('left', 'release', '', 0, 3, 5)
    retry(nil, 1000, function()
      local data = exec_lua('return _G.input_data')
      t.ok(data:find('\027[<0;49;63M', 1, true) ~= nil, 'expected 1016 press', data)
      t.ok(data:find('\027[<0;49;63m', 1, true) ~= nil, 'expected 1016 release', data)
    end)

    -- Update cell pixel size on the live terminal.
    ui_sess:request('nvim_ui_term_event', '_nero_cell_size', { 10, 20 })
    exec_lua('_G.input_data = ""')
    api.nvim_input_mouse('left', 'press', '', 0, 3, 5)
    api.nvim_input_mouse('left', 'release', '', 0, 3, 5)
    retry(nil, 1000, function()
      local data = exec_lua('return _G.input_data')
      t.ok(data:find('\027[<0;55;70M', 1, true) ~= nil, 'expected updated 1016 press', data)
      t.ok(data:find('\027[<0;55;70m', 1, true) ~= nil, 'expected updated 1016 release', data)
    end)

    -- Switch back to SGR cell mode (1006) while cell pixel size is still 10x20.
    api.nvim_chan_send(term, '\027[?1016l\027[?1006h')
    exec_lua('_G.input_data = ""')
    api.nvim_input_mouse('left', 'press', '', 0, 3, 5)
    api.nvim_input_mouse('left', 'release', '', 0, 3, 5)
    retry(nil, 1000, function()
      local data = exec_lua('return _G.input_data')
      t.ok(data:find('\027[<0;6;4M', 1, true) ~= nil, 'expected 1006 press', data)
      t.ok(data:find('\027[<0;6;4m', 1, true) ~= nil, 'expected 1006 release', data)
    end)
  end)
end)
