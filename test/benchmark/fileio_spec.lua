local t = require('test.testutil')
local n = require('test.functional.testnvim')()
local describe, it, before_each, after_each = t.describe, t.it, t.before_each, t.after_each

local path, undodir

describe('file load perf', function()
  before_each(function()
    n.clear()
    n.get_session().request_timeout = 60000
    path = t.tmpname()
    undodir = path .. '.undo-dir'
    n.fn.mkdir(undodir, 'p')
  end)

  after_each(function()
    os.remove(path)
    n.rmdir(undodir)
  end)

  -- Files are written immediately before loading, so these measure warm-cache
  -- reads. Keep startup, fixture creation and buffer destruction out of timing.
  for _, case in ipairs({
    { name = 'small', line = 'a short line', count = 100 },
    { name = 'short lines', line = '12345678 item', count = 500000 },
    { name = 'long lines', line = string.rep('abcdefgh', 1024), count = 8192 },
    { name = 'UTF-8', line = string.rep('你好世界', 8), count = 100000 },
    { name = 'CRLF', line = '12345678 item', count = 500000, eol = '\r\n' },
    { name = 'undo absent', line = '12345678 item', count = 500000, undofile = true },
    { name = 'undo present', line = '12345678 item', count = 500000, undofile = true, seed = true },
    {
      name = 'long lines undo present',
      line = string.rep('abcdefgh', 1024),
      count = 8192,
      undofile = true,
      seed = true,
    },
  }) do
    it('loads ' .. case.name, function()
      local file = assert(io.open(path, 'wb'))
      local row = case.line .. (case.eol or '\n')
      for _ = 1, case.count do
        assert(file:write(row))
      end
      assert(file:close())

      local result = n.exec_lua(function(input, config, undo_dir)
        vim.o.swapfile = false
        vim.o.undofile = config.undofile or false
        vim.o.undodir = undo_dir
        if config.seed then
          vim.bo.undofile = false
          vim.cmd.edit(vim.fn.fnameescape(input))
          vim.api.nvim_buf_set_lines(0, 0, 1, true, { 'previous state' })
          vim.cmd('let &undolevels = &undolevels')
          vim.api.nvim_buf_set_lines(0, 0, 1, true, { config.line })
          vim.cmd('let &undolevels = &undolevels')
          vim.cmd('wundo! ' .. vim.fn.fnameescape(vim.fn.undofile(input)))
          vim.cmd.bwipeout({ bang = true })
        end
        local samples = {}
        local rss_growth
        for round = 1, 7 do
          collectgarbage('collect')
          local rss = vim.uv.resident_set_memory()
          local start = vim.uv.hrtime()
          vim.cmd.edit(vim.fn.fnameescape(input))
          samples[round] = (vim.uv.hrtime() - start) / 1e6
          rss_growth = rss_growth or (vim.uv.resident_set_memory() - rss)
          assert(vim.api.nvim_buf_line_count(0) == config.count)
          assert(vim.bo.undofile == (config.undofile or false))
          if config.seed then
            assert(vim.fn.undotree().seq_cur > 0)
          end
          assert(vim.api.nvim_buf_get_lines(0, 0, 1, true)[1] == config.line)
          assert(vim.api.nvim_buf_get_lines(0, -2, -1, true)[1] == config.line)
          assert(
            vim.fn.line2byte(config.count + 1)
              == config.count * (#config.line + #(config.eol or '\n')) + 1
          )
          vim.cmd.bwipeout({ bang = true })
        end
        table.sort(samples)
        return { median_ms = samples[4], rss_growth = rss_growth }
      end, path, case, undodir)
      print(
        ('\nfile load %s (%d bytes, %d lines): %.3f ms median, %.2f MiB first-load RSS growth'):format(
          case.name,
          #row * case.count,
          case.count,
          result.median_ms,
          result.rss_growth / 1048576
        )
      )
    end)
  end
end)
