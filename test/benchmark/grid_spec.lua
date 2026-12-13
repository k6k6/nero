local t = require('test.testutil')
local n = require('test.functional.testnvim')()
local Screen = require('test.functional.ui.screen')

local describe, it = t.describe, t.it
local uv = vim.uv

--- Raw embedded instance: grid events are not decoded, so the measurement
--- covers the server-side redraw rather than the client.
local function spawn_embed()
  local stdin, stdout = assert(uv.new_pipe()), assert(uv.new_pipe())
  local proc = assert(uv.spawn(n.nvim_prog, {
    args = { '--embed', '--clean', '-n' },
    stdio = { stdin, stdout, nil },
  }, function() end))
  local ext = function(_, s)
    return s
  end
  local session = vim.mpack.Session({
    unpack = vim.mpack.Unpacker({ ext = { [0] = ext, [1] = ext, [2] = ext } }),
  })
  local received, sent = 0, 0
  stdout:read_start(function(err, data)
    assert(not err, err)
    local pos = 1
    while data and pos <= #data do
      local kind, _, _, _, next_pos = session:receive(data, pos)
      pos = next_pos
      if kind == 'response' then
        received = received + 1
      end
    end
  end)

  local function request(method, ...)
    stdin:write(session:request(true) .. vim.mpack.encode(method) .. vim.mpack.encode({ ... }))
    sent = sent + 1
    while received < sent do
      uv.run('once')
    end
  end
  local function close()
    proc:kill()
    stdin:close()
    stdout:close()
    proc:close()
  end
  return request, close
end

describe('grid resize perf', function()
  for _, size in ipairs({ { 80, 24 }, { 300, 100 }, { 999, 999 } }) do
    local width, height = size[1], size[2]
    it(('resize a UI to %dx%d'):format(width, height), function()
      local request, close = spawn_embed()
      request('nvim_ui_attach', width, height, { ext_linegrid = true, rgb = true })
      local times = {}
      for i = 1, 9 do
        local start = uv.hrtime()
        -- Alternate sizes so every round reallocates and redraws the grid.
        request('nvim_ui_try_resize', width - i % 2, height)
        request('nvim_eval', '1')
        times[i] = (uv.hrtime() - start) / 1e6
      end
      close()
      table.sort(times)
      print(('\nresize %dx%d: %.3f ms'):format(width, height, times[5]))
    end)
  end
end)

describe('long-line redraw perf', function()
  local path

  t.before_each(function()
    n.clear({ args = { '--clean' } })
    path = t.tmpname() .. '.min.js'
  end)

  t.after_each(function()
    n.command('bwipeout!')
    os.remove(path)
  end)

  for _, count in ipairs({ 12000, 48000 }) do
    it(('redraws a %d-module bundle'):format(count), function()
      local modules = {}
      for i = 0, count - 1 do
        modules[#modules + 1] = ("'module%d':function(value){return value+%d}"):format(i, i)
      end
      local text = 'const app={' .. table.concat(modules, ',') .. '};'
      t.write_file(path, text .. '\n')
      local screen = Screen.new(100, 30)
      n.command('edit ' .. n.fn.fnameescape(path))
      screen:expect({ any = 'module0' })
      t.eq(#text, n.eval('strlen(getline(1))'))
      local times = n.exec_lua(function()
        local samples = {}
        for i = 1, 9 do
          local start = vim.uv.hrtime()
          vim.cmd('redraw!')
          samples[i] = (vim.uv.hrtime() - start) / 1e6
        end
        return samples
      end)
      table.sort(times)
      print(('\nredraw %d-module bundle: %.3f ms'):format(count, times[5]))
    end)
  end

  it('navigates and undoes in a searched bundle', function()
    local modules = {}
    for i = 0, 47999 do
      modules[#modules + 1] = ("'module%d':function(value){return value+%d}"):format(i, i)
    end
    local text = 'const app={' .. table.concat(modules, ',') .. '};'
    t.write_file(path, text .. '\n')
    local times = { backword = {}, undo = {}, home = {} }
    for round = 0, 5 do
      n.clear({
        args_rm = { '--cmd' },
        args = { '--clean', '--cmd', n.runtime_set },
      })
      t.eq(0, n.eval('&verbose'))
      local screen = Screen.new(100, 30)
      local function shows(needle, present)
        return function()
          local cells = {}
          for _, cell in ipairs(screen._grids[1].rows[1]) do
            cells[#cells + 1] = cell.text
          end
          t.eq(present ~= false, table.concat(cells):find(needle, 1, true) ~= nil)
        end
      end
      n.command('set nomore shortmess+=I laststatus=2 showtabline=0')
      n.exec_lua("vim.o.statusline = '%f %m %l:%c'")
      n.command('colorscheme default')
      n.command('silent edit ' .. n.fn.fnameescape(path))
      n.command('set nowrap')
      screen:expect({ condition = shows('const app='), mode = 'normal' })

      local function moved_from(cursor)
        return function()
          t.neq(cursor, screen._cursor)
        end
      end
      local cursor = vim.deepcopy(screen._cursor)
      n.feed('$')
      screen:expect({ mode = 'normal', condition = moved_from(cursor) })
      n.feed('0')
      screen:expect({ condition = shows('const app='), mode = 'normal' })
      n.feed('/module47990<CR>')
      screen:expect({ condition = shows('module47990'), mode = 'normal' })
      n.feed('n')
      n.command('redraw')
      screen:expect({ condition = shows('module47990'), mode = 'normal' })

      cursor = vim.deepcopy(screen._cursor)
      local start = uv.hrtime()
      n.feed('b')
      screen:expect({ mode = 'normal', condition = moved_from(cursor) })
      local backword = (uv.hrtime() - start) / 1e6
      t.eq('MatchParen', n.fn.getmatches()[1].group)
      n.feed('ciwchanged<Esc>')
      screen:expect({ condition = shows('changed'), mode = 'normal' })
      start = uv.hrtime()
      n.feed('u')
      screen:expect({ condition = shows('changed', false), mode = 'normal' })
      local undo = (uv.hrtime() - start) / 1e6
      t.eq(text, n.api.nvim_get_current_line())
      start = uv.hrtime()
      n.feed('0')
      screen:expect({ condition = shows('const app='), mode = 'normal' })
      local home = (uv.hrtime() - start) / 1e6
      t.eq({ 1, 0 }, n.api.nvim_win_get_cursor(0))
      t.eq(0, n.eval('&modified'))
      if round > 0 then
        times.backword[#times.backword + 1] = backword
        times.undo[#times.undo + 1] = undo
        times.home[#times.home + 1] = home
      end
      n.command('bwipeout!')
    end
    for _, name in ipairs({ 'backword', 'undo', 'home' }) do
      table.sort(times[name])
      print(('\nbundle %s input-to-UI: %.3f ms median'):format(name, times[name][3]))
    end
  end)
end)
