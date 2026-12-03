local n = require('test.functional.testnvim')()
local t = require('test.testutil')

local describe, it, before_each = t.describe, t.it, t.before_each

describe('SHA-256', function()
  before_each(n.clear)

  local line =
    '2026-11-28T12:00:00.000Z [INFO] worker-0 id=0 delta alpha gamma qux beta retry server gamma delta cache timeout'

  it('sha256() of 33 MB', function()
    local samples = n.exec_lua(function(line_)
      local s = (line_ .. '\n'):rep(300000)
      local samples = {} --- @type number[]
      for i = 1, 7 do
        local t0 = vim.uv.hrtime()
        vim.fn.sha256(s)
        samples[i] = vim.uv.hrtime() - t0
      end
      return samples
    end, line)
    t.bench_report(samples, { label = 'sha256() of 33 MB' })
  end)

  it(':wundo of 300000 lines', function()
    local samples = n.exec_lua(function(line_)
      local lines = {} --- @type string[]
      for i = 1, 300000 do
        lines[i] = line_
      end
      vim.api.nvim_buf_set_lines(0, 0, -1, true, lines)
      local fname = vim.fn.tempname()
      local samples = {} --- @type number[]
      for i = 1, 7 do
        local t0 = vim.uv.hrtime()
        vim.cmd.wundo({ fname, bang = true })
        samples[i] = vim.uv.hrtime() - t0
      end
      os.remove(fname)
      return samples
    end, line)
    t.bench_report(samples, { label = ':wundo of 300000 lines' })
  end)
end)
