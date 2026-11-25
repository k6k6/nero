local t = require('test.testutil')
local n = require('test.functional.testnvim')()
local Screen = require('test.functional.ui.screen')

local describe, it, before_each = t.describe, t.it, t.before_each

describe('terminal refresh perf', function()
  before_each(function()
    n.clear()
    n.get_session().request_timeout = 120000
    n.command('set laststatus=0 cmdheight=0 noshowmode')
    Screen.new(120, 40)
  end)

  for _, kind in ipairs({ 'single row', 'progress bar', 'full scroll' }) do
    it(kind, function()
      local result = n.exec_lua(function(workload)
        local api = vim.api
        local width, height = 120, 40
        assert(api.nvim_win_get_width(0) == width)
        assert(api.nvim_win_get_height(0) == height)
        vim.bo.scrollback = 1
        local chan = api.nvim_open_term(0, { force_crlf = false })
        local expected, initial = {}, {}
        for row = 1, height do
          expected[row] = ('row%03d '):format(row) .. ('x'):rep(width - 8)
          initial[row] = ('\027[%d;1H%s'):format(row, expected[row])
        end

        local function await_row(row, text)
          assert(vim.wait(30000, function()
            local offset = api.nvim_buf_line_count(0) - height + row - 1
            return offset >= 0 and api.nvim_buf_get_lines(0, offset, offset + 1, true)[1] == text
          end, 1))
          vim.cmd 'redraw'
        end

        api.nvim_chan_send(chan, table.concat(initial))
        await_row(height, expected[height])
        local count, warmup = 120, 10
        local row = workload == 'single row' and math.floor(height / 2) or height
        local payloads, labels = {}, {}
        for frame = 1, count + warmup do
          local text = ('frame%04d'):format(frame)
          if workload == 'progress bar' then
            local filled = frame % 91
            text = text .. ' [' .. ('='):rep(filled) .. (' '):rep(90 - filled) .. ']'
          end
          labels[frame] = text
          payloads[frame] = workload == 'full scroll'
              and ('\027[%d;1H\r\n\027[2K%s'):format(height, text)
            or ('\027[%d;1H\027[2K%s'):format(row, text)
        end

        local function frame(i)
          if workload == 'full scroll' then
            table.remove(expected, 1)
            expected[height] = labels[i]
          else
            expected[row] = labels[i]
          end
          api.nvim_chan_send(chan, payloads[i])
          await_row(row, labels[i])
        end

        for i = 1, warmup do
          frame(i)
        end
        local changed_rows = 0
        api.nvim_buf_attach(0, false, {
          on_lines = function(_, _, _, first, _, last)
            changed_rows = changed_rows + last - first
          end,
        })
        local function cpu_ms()
          local usage = vim.uv.getrusage()
          return (usage.utime.sec + usage.stime.sec) * 1000
            + (usage.utime.usec + usage.stime.usec) / 1000
        end
        collectgarbage('collect')
        local cpu_start, start = cpu_ms(), vim.uv.hrtime()
        for i = warmup + 1, warmup + count do
          frame(i)
        end
        local elapsed_ms = (vim.uv.hrtime() - start) / 1e6
        local cpu_elapsed_ms = cpu_ms() - cpu_start
        assert(api.nvim_buf_line_count(0) == height + (workload == 'full scroll' and 1 or 0))
        if workload == 'full scroll' then
          assert(api.nvim_buf_get_lines(0, 0, 1, true)[1] == labels[count + warmup - height])
        end
        local actual = api.nvim_buf_get_lines(0, -height - 1, -1, true)
        assert(vim.deep_equal(expected, actual), vim.inspect(actual))
        return {
          count = count,
          cpu_ms = cpu_elapsed_ms,
          elapsed_ms = elapsed_ms,
          changed_rows = changed_rows,
        }
      end, kind)
      print(
        ('\nterminal refresh %s frames=%d: cpu=%.3f ms, elapsed=%.3f ms, changed_rows=%d'):format(
          kind,
          result.count,
          result.cpu_ms,
          result.elapsed_ms,
          result.changed_rows
        )
      )
    end)
  end
end)
