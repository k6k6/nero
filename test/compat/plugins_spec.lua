-- Third-party sources are fetched only by cargo xtask plugin-fetch/plugin-test.
-- Keep this suite outside functional/ so ordinary tests remain offline.
local t = require('test.testutil')
local n = require('test.functional.testnvim')()
local Screen = require('test.functional.ui.screen')
local eq, exec_lua, api = t.eq, n.exec_lua, n.api
local describe, it, before_each, after_each = t.describe, t.it, t.before_each, t.after_each
local plugins = assert(os.getenv('NERO_PLUGIN_DIR'), 'run cargo xtask plugin-test')
local root = assert(os.getenv('NVIM_TEST_SOURCE_DIR'))
local fixture = t.tmpname() .. '-plugins'

describe('pinned plugin workflows', function()
  before_each(function()
    n.clear()
    Screen.new(80, 24)
    exec_lua(function(directory, lock, workspace)
      vim.fn.mkdir(workspace, 'p')
      vim.cmd.cd(workspace)
      for _, plugin in ipairs(vim.json.decode(table.concat(vim.fn.readfile(lock), '\n'))) do
        vim.opt.runtimepath:append(directory .. '/' .. plugin.name)
      end
      vim.opt.runtimepath:prepend(directory .. '/nvim-treesitter/runtime')
    end, plugins, root .. '/test/compat/plugins.lock.json', fixture)
  end)

  after_each(function()
    n.clear()
    vim.fn.delete(fixture, 'rf')
  end)

  it(
    'nvim-lspconfig and nvim-cmp attach, publish diagnostics, and accept LSP completion',
    function()
      exec_lua(function(server)
        local cmp = require('cmp')
        cmp.setup({
          completion = { autocomplete = false },
          sources = { { name = 'nvim_lsp' } },
          snippet = {
            expand = function(args)
              vim.snippet.expand(args.body)
            end,
          },
        })
        require('cmp_nvim_lsp').setup()
        assert(vim.list_contains(vim.lsp.config.lua_ls.filetypes, 'lua'))
        vim.lsp.config('lua_ls', {
          cmd = { 'python3', server },
          root_dir = vim.uv.cwd(),
          capabilities = require('cmp_nvim_lsp').default_capabilities(),
        })
        vim.lsp.enable('lua_ls')
        vim.cmd.edit('completion.lua')
        vim.bo.filetype = 'lua'
      end, root .. '/test/compat/lsp_server.py')
      t.retry(100, 10000, function()
        eq('nero diagnostic', exec_lua([[return (vim.diagnostic.get(0)[1] or {}).message]]))
      end)
      n.feed('inero_')
      exec_lua([[require('cmp').complete()]])
      t.retry(100, 10000, function()
        eq(
          'nero_completion',
          exec_lua([[return (require('cmp').get_entries()[1] or {}).completion_item.label]])
        )
      end)
      exec_lua([[require('cmp').confirm({ select = true })]])
      t.retry(100, 10000, function()
        eq('nero_completion', n.curbuf_contents())
      end)
      n.feed('<Esc>')
      exec_lua([[vim.lsp.enable('lua_ls', false)]])
    end
  )

  it('nvim-treesitter queries parse, highlight, and update after an edit', function()
    exec_lua(function(directory)
      require('nvim-treesitter').setup({ install_dir = vim.uv.cwd() .. '/parsers' })
      local query_path = vim.api.nvim_get_runtime_file('queries/lua/highlights.scm', false)[1]
      assert(query_path:find(directory, 1, true), query_path)
      vim.bo.filetype = 'lua'
      vim.api.nvim_buf_set_lines(0, 0, -1, true, { 'local answer = 42', 'return answer' })
      vim.treesitter.start(0, 'lua')
      local parser = vim.treesitter.get_parser(0)
      assert(not parser:parse()[1]:root():has_error())
      local query = assert(vim.treesitter.query.get('lua', 'highlights'))
      local captures = 0
      for _ in query:iter_captures(parser:parse()[1]:root(), 0) do
        captures = captures + 1
      end
      assert(captures > 0)
      vim.api.nvim_buf_set_lines(0, 0, 1, true, { 'local answer = "updated"' })
      assert(not parser:parse()[1]:root():has_error())
      assert(vim.treesitter.highlighter.active[vim.api.nvim_get_current_buf()])
    end, plugins)
  end)

  it('Telescope searches real files and opens the selected result', function()
    exec_lua(function()
      vim.fn.writefile({ 'selected content' }, 'needle.txt')
      vim.fn.writefile({ 'other content' }, 'other.txt')
      require('telescope').setup({ defaults = { initial_mode = 'normal' } })
      require('telescope.builtin').find_files({
        cwd = vim.uv.cwd(),
        default_text = 'needle',
        hidden = true,
      })
    end)
    t.retry(100, 10000, function()
      eq(
        'needle.txt',
        exec_lua([[return (require('telescope.actions.state').get_selected_entry() or {}).value]])
      )
    end)
    exec_lua([[require('telescope.actions').select_default(vim.api.nvim_get_current_buf())]])
    t.retry(100, 10000, function()
      eq('selected content', n.curbuf_contents())
    end)
  end)

  it('ToggleTerm runs a PTY command and preserves its buffer across hide/show', function()
    exec_lua(function()
      require('toggleterm').setup({ start_in_insert = false })
      _G.test_terminal = require('toggleterm.terminal').Terminal:new({
        cmd = 'cat',
        close_on_exit = false,
        direction = 'horizontal',
      })
      test_terminal:open()
      test_terminal:send('nero-terminal-output', false)
    end)
    t.retry(100, 10000, function()
      eq(
        true,
        exec_lua(
          [[return table.concat(vim.api.nvim_buf_get_lines(test_terminal.bufnr, 0, -1, true), '\n'):find('nero-terminal-output', 1, true) ~= nil]]
        )
      )
    end)
    local buffer = api.nvim_get_current_buf()
    exec_lua([[test_terminal:close(); test_terminal:open()]])
    eq(buffer, api.nvim_get_current_buf())
    exec_lua([[test_terminal:shutdown()]])
  end)

  it('Persistence restores two files, layout, and cursor positions', function()
    exec_lua(function()
      require('persistence').setup({ dir = vim.uv.cwd() .. '/sessions/', need = 1, branch = false })
      vim.fn.writefile({ 'one', 'two', 'three' }, 'one.txt')
      vim.fn.writefile({ 'alpha', 'beta', 'gamma' }, 'two.txt')
      vim.cmd.edit('one.txt')
      vim.api.nvim_win_set_cursor(0, { 2, 1 })
      vim.cmd.vsplit('two.txt')
      vim.api.nvim_win_set_cursor(0, { 3, 2 })
      require('persistence').save()
      vim.cmd('only | enew')
      require('persistence').load()
      require('persistence').stop()
    end)
    eq(2, #api.nvim_tabpage_list_wins(0))
    local positions = exec_lua(function()
      local result = {}
      for _, win in ipairs(vim.api.nvim_tabpage_list_wins(0)) do
        result[vim.fs.basename(vim.api.nvim_buf_get_name(vim.api.nvim_win_get_buf(win)))] =
          vim.api.nvim_win_get_cursor(win)
      end
      return result
    end)
    eq({ ['one.txt'] = { 2, 1 }, ['two.txt'] = { 3, 2 } }, positions)
  end)
end)
