local t = require('test.testutil')
local n = require('test.functional.testnvim')()
local describe, it, before_each, after_each = t.describe, t.it, t.before_each, t.after_each

local swapdir

describe('swap preserve perf', function()
  before_each(function()
    n.clear()
    n.get_session().request_timeout = 60000
    swapdir = t.tmpname() .. '.swap-dir'
    n.fn.mkdir(swapdir, 'p')
  end)

  after_each(function()
    n.command('%bwipeout!')
    n.rmdir(swapdir)
  end)

  for _, case in ipairs({
    { name = 'small', count = 100, width = 80 },
    { name = 'short lines', count = 100000, width = 80 },
    { name = 'long lines', count = 8192, width = 8192 },
  }) do
    it('preserves ' .. case.name, function()
      local result = n.exec_lua(function(dir, config)
        vim.o.directory = dir .. '//'
        vim.o.undolevels = -1
        vim.o.updatetime = 1000000
        -- :preserve always flushes the swap file, even with 'nofsync'.
        -- These timings include that storage latency.
        local initial, edits = {}, {}
        local lines = {}
        for i = 1, config.count do
          lines[i] = string.rep('x', config.width)
        end
        for round = 1, 7 do
          vim.cmd.enew({ bang = true })
          vim.bo.swapfile = true
          vim.cmd.file('swap-benchmark-buffer')
          vim.api.nvim_buf_set_lines(0, 0, -1, true, lines)
          local start = vim.uv.hrtime()
          vim.cmd('preserve')
          initial[round] = (vim.uv.hrtime() - start) / 1e6
          assert(
            vim.uv.fs_stat(vim.fn.swapname(vim.api.nvim_get_current_buf())).size
              > config.count * config.width
          )
          vim.api.nvim_buf_set_lines(
            0,
            math.floor(config.count / 2),
            math.floor(config.count / 2) + 1,
            true,
            { 'changed' }
          )
          start = vim.uv.hrtime()
          vim.cmd('preserve')
          edits[round] = (vim.uv.hrtime() - start) / 1e6
          vim.cmd.bwipeout({ bang = true })
        end
        table.sort(initial)
        table.sort(edits)
        return { initial = initial[4], edit = edits[4] }
      end, swapdir, case)
      print(
        ('\nswap %s: %.3f ms initial, %.3f ms after one edit (median of 7)'):format(
          case.name,
          result.initial,
          result.edit
        )
      )
    end)
  end
end)
