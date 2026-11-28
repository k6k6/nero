local t = require('test.testutil')
local n = require('test.functional.testnvim')()
local describe, it, before_each, after_each = t.describe, t.it, t.before_each, t.after_each
local eq = t.eq
local path, undodir

describe('automatic undo when reading a file', function()
  before_each(function()
    n.clear()
    path = t.tmpname()
    undodir = path .. '.undo-dir'
    n.fn.mkdir(undodir, 'p')
    n.command('set noswapfile undofile nofixendofline')
    n.api.nvim_set_option_value('undodir', undodir, {})
  end)

  after_each(function()
    os.remove(path)
    n.rmdir(undodir)
  end)

  local function edit(args)
    n.command('edit ' .. (args or '') .. ' ' .. n.fn.fnameescape(path))
  end

  local function seed(bytes, args)
    t.write_file(path, bytes)
    edit(args)
    local first = n.api.nvim_buf_get_lines(0, 0, 1, true)[1]
    n.api.nvim_buf_set_lines(0, 0, 1, true, { 'changed ' .. first })
    n.command('write')
    local undo = n.fn.undofile(path)
    eq(1, n.fn.filereadable(undo))
    n.command('bwipeout!')
    return first, undo
  end

  for _, case in ipairs({
    { name = 'unix', bytes = 'first\n' .. string.rep('line\n', 20000) },
    { name = 'DOS', bytes = 'first\r\n' .. string.rep('line\r\n', 20000) },
    { name = 'Mac', bytes = 'first\r' .. string.rep('line\r', 20000), args = '++ff=mac' },
    {
      name = 'NUL and missing final EOL',
      bytes = 'first\0line\n' .. string.rep('line\n', 20000) .. 'last',
    },
    { name = 'encoding retry', bytes = 'first\n' .. string.rep('line\n', 20000) .. 'caf\233\n' },
    { name = 'empty file', bytes = '' },
  }) do
    for _, late in ipairs({ false, true }) do
      it(
        'loads '
          .. case.name
          .. ' undo '
          .. (late and 'created during reading' or 'already present'),
        function()
          if case.name == 'encoding retry' then
            n.command('set fileencodings=utf-8,latin1')
          end
          local first, undo = seed(case.bytes, case.args)
          if late then
            n.exec_lua(function(undo_path)
              assert(vim.uv.fs_rename(undo_path, undo_path .. '.pending'))
              vim.api.nvim_create_autocmd('BufReadPre', {
                once = true,
                callback = function()
                  -- The native timer runs at the first read/poll boundary, after
                  -- the initial undo-file lookup. No sleep or filesystem race.
                  local timer = assert(vim.uv.new_timer())
                  timer:start(0, 0, function()
                    timer:stop()
                    timer:close()
                    assert(vim.uv.fs_rename(undo_path .. '.pending', undo_path))
                    _G.undo_appeared = true
                  end)
                end,
              })
            end, undo)
          end
          edit(case.args)
          if case.name == 'NUL and missing final EOL' then
            eq(false, n.api.nvim_get_option_value('endofline', { buf = 0 }))
          end
          if late then
            eq(true, n.exec_lua('return _G.undo_appeared'))
          end
          eq(1, n.eval('undotree().seq_cur > 0'))
          n.command('undo')
          eq({ first }, n.api.nvim_buf_get_lines(0, 0, 1, true))
        end
      )
    end
  end

  it('honors undodir changes in BufReadPre', function()
    local first = seed('first\nlast\n')
    n.api.nvim_set_option_value('undodir', undodir .. '/missing', {})
    n.exec_lua(function(dir)
      vim.api.nvim_create_autocmd('BufReadPre', {
        once = true,
        callback = function()
          vim.o.undodir = dir
        end,
      })
    end, undodir)
    edit()
    n.command('undo')
    eq({ first }, n.api.nvim_buf_get_lines(0, 0, 1, true))
  end)

  it('rejects stale undo and preserves diagnostics for an invalid undo file', function()
    local _, undo = seed('first\nlast\n')
    t.write_file(path, 'different\nlast\n')
    edit()
    eq(0, n.eval('undotree().seq_cur'))
    n.command('bwipeout!')
    t.write_file(undo, 'invalid undo file')
    local ok, err = pcall(edit)
    eq(false, ok)
    t.matches('E823:', err)
  end)
end)
