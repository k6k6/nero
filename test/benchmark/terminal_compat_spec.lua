local t = require('test.testutil')
local n = require('test.functional.testnvim')()
local Screen = require('test.functional.ui.screen')
local describe, it, before_each = t.describe, t.it, t.before_each

describe('terminal compatibility perf', function()
  before_each(function()
    n.clear()
    n.command('set laststatus=0 cmdheight=0 noshowmode')
    Screen.new(80, 24)
  end)

  for _, case in ipairs({
    { name = 'colored erase', control = '\027[2J\027[H' },
    { name = 'colored region scroll', control = '\027[2;23r\027[3S\027[2T\027[r\027[H' },
  }) do
    it(case.name, function()
      local result = n.exec_lua(function(control)
        local api = vim.api
        local chan = api.nvim_open_term(0, { force_crlf = false })
        local count = 1000
        local frames = {}
        for i = 1, count do
          frames[i] = ('\027[38;2;%d;52;86;48;2;101;67;33m'):format(i % 256) .. control .. 'frame'
        end
        local data = table.concat(frames)
        api.nvim_chan_send(chan, data .. '\027[0m\027[Hwarm!')
        assert(vim.wait(30000, function()
          return api.nvim_buf_get_lines(0, 0, 1, true)[1] == 'warm!'
        end, 1))
        vim.cmd 'redraw'
        data = data .. '\027[0m\027[Hdone'
        collectgarbage('collect')
        local start = vim.uv.hrtime()
        api.nvim_chan_send(chan, data)
        local parsed = vim.uv.hrtime()
        assert(vim.wait(30000, function()
          return api.nvim_buf_get_lines(0, 0, 1, true)[1] == 'donee'
        end, 1))
        vim.cmd 'redraw'
        local refreshed = vim.uv.hrtime()
        return {
          count = count,
          parse_ms = (parsed - start) / 1e6,
          refreshed_ms = (refreshed - start) / 1e6,
        }
      end, case.control)
      print(
        ('\nterminal %s frames=%d: parse=%.3f ms, refreshed=%.3f ms'):format(
          case.name,
          result.count,
          result.parse_ms,
          result.refreshed_ms
        )
      )
    end)
  end
end)
