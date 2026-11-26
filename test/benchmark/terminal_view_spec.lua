local t = require('test.testutil')
local n = require('test.functional.testnvim')()
local Screen = require('test.functional.ui.screen')

local describe, it, before_each = t.describe, t.it, t.before_each

describe('terminal synchronized history redraw perf', function()
  before_each(function()
    n.clear()
    n.get_session().request_timeout = 120000
    n.command('set laststatus=0 cmdheight=0 noshowmode scrollback=100000')
    Screen.new(80, 24)
  end)

  for _, count in ipairs({ 1000, 10000 }) do
    it(('replays %d rows while reading history'):format(count), function()
      local result = n.exec_lua(function(rows)
        local api = vim.api
        local chan = api.nvim_open_term(0, { force_crlf = false })
        local lines = {}
        for row = 1, rows do
          lines[row] = ('row %06d'):format(row)
        end
        local prefix = '\027[?2026h\027[2J\027[H\027[3J' .. table.concat(lines, '\r\n')
        local function frame(number)
          local tail = ('frame %04d'):format(number)
          api.nvim_chan_send(chan, prefix .. '\r\n' .. tail .. '\027[?2026l')
          assert(vim.wait(30000, function()
            return api.nvim_buf_get_lines(0, -2, -1, true)[1] == tail
          end, 1))
          vim.cmd('redraw')
          -- Reset before each frame so the unmodified binary measures the same
          -- reading scenario after it loses the position on its previous frame.
          api.nvim_win_set_cursor(0, { math.floor(rows / 2), 4 })
        end
        for number = 1, 3 do
          frame(number)
        end
        collectgarbage('collect')
        local started = vim.uv.hrtime()
        for number = 4, 23 do
          frame(number)
        end
        return (vim.uv.hrtime() - started) / 1e6
      end, count)
      print(('\nterminal history redraw rows=%d frames=20: elapsed=%.3f ms'):format(count, result))
    end)
  end
end)
