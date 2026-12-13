local n = require('test.functional.testnvim')()
local t = require('test.testutil')

local describe, it, before_each = t.describe, t.it, t.before_each

describe('multi-line message output', function()
  before_each(n.clear)

  --- Times capturing the output of `cmd` while g:text holds a 20,002-line
  --- table dump.
  local function bench(label, cmd)
    local samples = n.exec_lua(function(cmd_)
      local tbl = {} --- @type table<string, table>
      for i = 1, 4000 do
        tbl['key' .. i] = { name = 'item' .. i, value = i * 3, tags = { 'a', 'b' } }
      end
      vim.g.text = vim.inspect(tbl)
      local samples = {} --- @type number[]
      for i = 1, 7 do
        local t0 = vim.uv.hrtime()
        vim.api.nvim_exec2(cmd_, { output = true })
        samples[i] = vim.uv.hrtime() - t0
      end
      return samples
    end, cmd)
    t.bench_report(samples, { label = label })
  end

  it('captures print() of 20,002 lines', function()
    bench('nvim_exec2() of print() with 20,002 lines', 'lua print(vim.g.text)')
  end)

  it('captures :echo of 20,002 lines', function()
    bench('nvim_exec2() of :echo with 20,002 lines', 'echo g:text')
  end)
end)
