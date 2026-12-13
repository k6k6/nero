local n = require('test.functional.testnvim')()
local t = require('test.testutil')
local Screen = require('test.functional.ui.screen')

local describe, it, before_each, after_each = t.describe, t.it, t.before_each, t.after_each
local clear = n.clear
local exec_lua = n.exec_lua

describe('extmark perf', function()
  before_each(function()
    clear()

    exec_lua([[
      out = {}
      function start()
        ts = vim.uv.hrtime()
      end
      function stop(name)
        out[#out+1] = ('%14.6f ms - %s'):format((vim.uv.hrtime() - ts) / 1000000, name)
      end
    ]])
  end)

  after_each(function()
    for _, line in ipairs(exec_lua([[return out]])) do
      print(line)
    end
  end)

  it('repeatedly calling nvim_buf_clear_namespace #28615', function()
    exec_lua([[
      vim.api.nvim_buf_set_lines(0, 0, -1, true, { 'foo', 'bar' })
      local ns0 = vim.api.nvim_create_namespace('ns0')
      local ns1 = vim.api.nvim_create_namespace('ns1')

      for _ = 1, 10000 do
        vim.api.nvim_buf_set_extmark(0, ns0, 0, 0, {})
      end
      vim.api.nvim_buf_set_extmark(0, ns1, 1, 0, {})

      start()
      for _ = 1, 10000 do
        vim.api.nvim_buf_clear_namespace(0, ns1, 0, -1)
      end
      stop('nvim_buf_clear_namespace')
    ]])
  end)

  it('many non-wrapped virtual lines', function()
    local screen = Screen.new(40, 999)
    exec_lua([[
      vim.cmd('1new')
      vim.api.nvim_buf_set_lines(0, 0, -1, true, { 'line1', 'line2', 'line3' })
      local ns = vim.api.nvim_create_namespace('virt_lines')
      local virt_lines = {}
      for i = 1, 2000 do
        virt_lines[i] = { { 'VIRT_LINE', 'ErrorMsg' } }
      end
      vim.api.nvim_buf_set_extmark(0, ns, 0, 0, { virt_lines = virt_lines })
    ]])

    exec_lua([[
      vim.cmd('resize 995')

      start()
      vim.cmd('redraw')
      stop('redraw with virt lines at the bottom')
    ]])
    screen:expect([[
      ^line1                                   |
      {9:VIRT_LINE}                               |*994
      {3:[No Name] [+]                           }|
                                              |
      {2:[No Name]                               }|
                                              |
    ]])

    n.command('resize 1')
    screen:expect([[
      ^line1                                   |
      {3:[No Name] [+]                           }|
                                              |
      {1:~                                       }|*994
      {2:[No Name]                               }|
                                              |
    ]])

    exec_lua([[
      vim.cmd('resize 995')

      start()
      vim.cmd('normal! j')
      stop('moving cursor down to line 2')

      start()
      vim.cmd('normal! j')
      stop('moving cursor down to line 3')

      start()
      vim.cmd('redraw')
      stop('redraw with virt lines at the top')
    ]])
    screen:expect([[
      {9:VIRT_LINE}                               |*993
      line2                                   |
      ^line3                                   |
      {3:[No Name] [+]                           }|
                                              |
      {2:[No Name]                               }|
                                              |
    ]])

    exec_lua([[
      start()
      vim.cmd('normal! k')
      stop('moving cursor up to line 2')

      start()
      vim.cmd('normal! k')
      stop('moving cursor up to line 1')
    ]])
  end)
end)

describe('diagnostic editing perf', function()
  local path

  before_each(function()
    path = t.tmpname() .. '.lua'
    local lines = {}
    for i = 0, 11999 do
      lines[#lines + 1] = ("local value_%05d = { name = 'item %d', enabled = true }"):format(i, i)
    end
    t.write_file(path, table.concat(lines, '\n') .. '\n')
  end)

  after_each(function()
    n.command('bwipeout!')
    os.remove(path)
  end)

  it('types with 2000 diagnostics in split windows', function()
    local samples = {}
    for round = 0, 5 do
      clear({
        args_rm = { '--cmd' },
        args = { '--clean', '--cmd', n.runtime_set },
      })
      local screen = Screen.new(100, 30)
      n.command('set nomore shortmess+=I laststatus=2 showtabline=0')
      exec_lua("vim.o.statusline = '%f %m %l:%c'")
      n.command('colorscheme default')
      n.command('silent edit ' .. n.fn.fnameescape(path))
      exec_lua("vim.treesitter.start(0, 'lua')")
      n.command('set number relativenumber cursorline signcolumn=yes')
      n.command('vsplit | setlocal wrap')
      exec_lua(function()
        local ns = vim.api.nvim_create_namespace('diagnostic-edit-bench')
        local diagnostics = {}
        for i = 0, 11999, 6 do
          diagnostics[#diagnostics + 1] = {
            lnum = i,
            col = 6,
            end_lnum = i,
            end_col = 17,
            message = 'Unused declaration: check the result and its callers',
            severity = (i % 4) + 1,
            source = 'workspace checker',
            code = 'W001',
          }
        end
        vim.diagnostic.config({
          virtual_text = true,
          signs = true,
          underline = true,
          severity_sort = true,
        })
        vim.diagnostic.set(ns, 0, diagnostics)
      end)
      n.feed('1000Gzt')
      screen:expect({ any = 'value_00999', mode = 'normal' })
      local start = vim.uv.hrtime()
      n.feed('Olocal inserted = 42<Esc>')
      screen:expect({ any = 'local inserted', mode = 'normal' })
      local elapsed = (vim.uv.hrtime() - start) / 1e6
      t.eq('local inserted = 42', n.api.nvim_get_current_line())
      t.eq(2000, exec_lua('return #vim.diagnostic.get(0)'))
      if round > 0 then
        samples[#samples + 1] = elapsed
      end
      n.command('bwipeout!')
    end
    table.sort(samples)
    print(('\ndiagnostic typing input-to-UI: %.3f ms median'):format(samples[3]))
  end)
end)
