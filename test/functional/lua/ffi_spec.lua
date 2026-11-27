local t = require('test.testutil')
local n = require('test.functional.testnvim')()

local describe, it, before_each, pending = t.describe, t.it, t.before_each, t.pending
local eq = t.eq
local exec_lua = n.exec_lua
local clear = n.clear

before_each(clear)

describe('LuaJIT FFI', function()
  it('retains variable-length allocations across JIT side exits', function()
    if not exec_lua("return pcall(require, 'ffi')") then
      pending('N/A: missing LuaJIT FFI')
    end

    eq(
      50,
      exec_lua(function()
        local ffi = require('ffi')
        local values = {}
        for i = 1, 300 do
          local value = ffi.new('int32_t[?]', 32)
          value[0] = i
          if i > 250 then
            values[#values + 1] = value
          end
        end
        for i, value in ipairs(values) do
          assert(ffi.sizeof(value) == 128)
          assert(value[0] == i + 250)
        end
        return #values
      end)
    )
  end)
end)

describe('ffi.cdef', function()
  before_each(function()
    if not exec_lua("return pcall(require, 'ffi')") then
      pending('N/A: missing LuaJIT FFI')
    end
  end)

  it('can use Neovim core functions', function()
    eq(
      12,
      exec_lua(function()
        local ffi = require('ffi')

        ffi.cdef [[
        typedef struct window_S win_T;
        int win_col_off(win_T *wp);
        extern win_T *curwin;
      ]]

        vim.cmd('set number numberwidth=4 signcolumn=yes:4')

        return ffi.C.win_col_off(ffi.C.curwin)
      end)
    )

    eq(
      20,
      exec_lua(function()
        local ffi = require('ffi')

        ffi.cdef [[
        typedef struct {} stl_hlrec_t;
        typedef struct {} StlClickRecord;
        typedef struct {} statuscol_T;
        typedef struct {} Error;
        typedef struct {
          char *data;
          size_t size;
        } CharBuf;

        win_T *find_window_by_handle(int Window, Error *err);

        int build_stl_str_hl(
          win_T *wp,
          CharBuf out,
          char *fmt,
          int opt_idx,
          int opt_scope,
          int fillchar,
          int maxwidth,
          stl_hlrec_t **hltab,
          size_t *hltab_len,
          StlClickRecord **tabtab,
          statuscol_T *scp
        );
      ]]

        local out = ffi.new('char[1024]')
        assert(ffi.C.find_window_by_handle(-1, ffi.new('Error')) == nil)
        return ffi.C.build_stl_str_hl(
          ffi.C.find_window_by_handle(0, ffi.new('Error')),
          ffi.new('CharBuf', { out, ffi.sizeof(out) }),
          ffi.cast('char*', 'StatusLineOfLength20'),
          -1,
          0,
          0,
          0,
          nil,
          nil,
          nil,
          nil
        )
      end)
    )

    -- Check that extern symbols are exported and accessible
    eq(
      true,
      exec_lua(function()
        local ffi = require('ffi')

        ffi.cdef('uint64_t display_tick;')

        return ffi.C.display_tick >= 0
      end)
    )
  end)

  it('exposes fold_info to statuscolumn callbacks', function()
    eq(
      { ' 1:0', { 2, 1, 1, 3 }, { 2, 1, 1, 0 } },
      exec_lua(function()
        local ffi = require('ffi')
        ffi.cdef [[
          typedef struct {} Error;
          typedef struct {} win_T;
          typedef struct { int start, level, llevel, lines; } foldinfo_T;
          win_T *find_window_by_handle(int Window, Error *err);
          foldinfo_T fold_info(win_T *wp, int lnum);
        ]]
        vim.api.nvim_buf_set_lines(0, 0, -1, false, { 'one', 'two', 'three', 'four', 'five' })
        vim.cmd('set foldmethod=manual foldenable foldlevel=0 number')
        vim.cmd('2,4fold')
        local wp = ffi.C.find_window_by_handle(0, ffi.new('Error'))
        local function fold()
          local info = ffi.C.fold_info(wp, 2)
          return { info.start, info.level, info.llevel, info.lines }
        end
        -- Plugins such as snacks.statuscolumn catch errors and return an empty column.
        _G.ffi_statuscolumn = function()
          local ok, ret = pcall(function()
            local info = ffi.C.fold_info(wp, vim.v.lnum)
            return ('%%=%d:%d'):format(vim.v.lnum, info.level)
          end)
          return ok and ret or ''
        end
        local column = vim.api.nvim_eval_statusline('%!v:lua.ffi_statuscolumn()', {
          use_statuscol_lnum = 1,
        }).str
        local closed = fold()
        vim.cmd('2foldopen')
        return { column, closed, fold() }
      end)
    )
  end)

  it('shares live search state with LuaJIT FFI', function()
    eq(
      { 2147483647, { 0, 10 }, { 1, 5 }, true, false, 2, false },
      exec_lua(function()
        local ffi = require('ffi')
        ffi.cdef [[
          typedef struct {
            bool hl_match;
            int32_t match_lines, match_endcol, first_line, last_line;
            bool no_smartcase;
            int cmdlen;
            bool no_hlsearch;
          } SearchState;
          extern SearchState Search;
        ]]
        local initial_last = ffi.C.Search.last_line
        vim.api.nvim_buf_set_lines(0, 0, -1, false, { 'zero', 'hit target tail', 'three' })
        vim.fn.search('target', 'W')
        local single = { ffi.C.Search.match_lines, ffi.C.Search.match_endcol }
        vim.api.nvim_win_set_cursor(0, { 1, 0 })
        vim.fn.search([[target\_s\+tail\_s\+three]], 'W')
        local multi = { ffi.C.Search.match_lines, ffi.C.Search.match_endcol }
        vim.cmd('nohlsearch')
        local hidden = ffi.C.Search.no_hlsearch
        vim.cmd('set hlsearch')
        local shown = ffi.C.Search.no_hlsearch
        vim.api.nvim_win_set_cursor(0, { 1, 0 })
        vim.cmd('set ignorecase smartcase')
        ffi.C.Search.no_smartcase = true
        local found = vim.fn.search('TARGET', 'W')
        return { initial_last, single, multi, hidden, shown, found, ffi.C.Search.no_smartcase }
      end)
    )
  end)

  it('shares textlock and no_mapping with callbacks and FFI writers', function()
    exec_lua(function()
      local ffi = require('ffi')
      ffi.cdef('extern int textlock; extern int no_mapping;')
      vim.api.nvim_buf_attach(0, false, {
        on_lines = function()
          _G.ffi_locked = ffi.C.textlock > 0
        end,
      })
      vim.api.nvim_set_current_line('y')
      vim.keymap.set('i', 'x', 'y')
    end)
    eq(
      { 'y', true, 0 },
      exec_lua('return { vim.api.nvim_get_current_line(), ffi_locked, require("ffi").C.textlock }')
    )
    eq(
      { false, true, 'y' },
      exec_lua(function()
        local ffi = require('ffi')
        ffi.C.textlock = ffi.C.textlock + 1
        local ok, err = pcall(vim.api.nvim_set_current_line, 'forbidden')
        ffi.C.textlock = ffi.C.textlock - 1
        return { ok, not ok and err:find('E565', 1, true) ~= nil, vim.api.nvim_get_current_line() }
      end)
    )
    exec_lua('require("ffi").C.no_mapping = 1')
    n.feed('ox<Esc>')
    exec_lua('require("ffi").C.no_mapping = 0')
    eq({ 'y', 'x' }, n.api.nvim_buf_get_lines(0, 0, -1, false))
  end)

  it('exposes live command preview state', function()
    local Screen = require('test.functional.ui.screen')
    local screen = Screen.new(60, 8)
    exec_lua(function()
      require('ffi').cdef('extern bool cmdpreview;')
      vim.api.nvim_buf_set_lines(0, 0, -1, false, { 'target' })
      vim.o.inccommand = 'nosplit'
    end)
    n.feed(':%s/target/replacement/')
    screen:expect({ any = 'replacement' })
    eq(true, exec_lua('return require("ffi").C.cmdpreview'))
    n.feed('<Esc>')
    eq(false, exec_lua('return require("ffi").C.cmdpreview'))
  end)
end)
