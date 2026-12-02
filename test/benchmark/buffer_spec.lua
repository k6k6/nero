local n = require('test.functional.testnvim')()
local t = require('test.testutil')

local describe, it, before_each = t.describe, t.it, t.before_each

describe('buffer list', function()
  before_each(n.clear)

  it(':badd 2000 files', function()
    local samples = n.exec_lua(function()
      local samples = {} --- @type number[]
      for i = 1, 5 do
        local t0 = vim.uv.hrtime()
        for j = 1, 2000 do
          vim.cmd.badd('Xbench/file' .. j .. '.txt')
        end
        samples[i] = vim.uv.hrtime() - t0
        vim.cmd('silent %bwipeout!')
      end
      return samples
    end)
    t.bench_report(samples, { label = ':badd 2000 files' })
  end)

  it('setqflist() 10000 entries in 2000 files', function()
    local samples = n.exec_lua(function()
      local items = {} --- @type table[]
      for j = 1, 2000 do
        for lnum = 1, 5 do
          items[#items + 1] = { filename = 'Xbench/file' .. j .. '.c', lnum = lnum, text = 'x' }
        end
      end
      local samples = {} --- @type number[]
      for i = 1, 5 do
        local t0 = vim.uv.hrtime()
        vim.fn.setqflist(items, 'r')
        samples[i] = vim.uv.hrtime() - t0
        vim.fn.setqflist({}, 'f')
        vim.cmd('silent %bwipeout!')
      end
      return samples
    end)
    t.bench_report(samples, { label = 'setqflist() 10000 entries in 2000 files' })
  end)
end)
