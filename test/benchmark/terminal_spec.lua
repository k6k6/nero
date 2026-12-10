local t = require('test.testutil')
local n = require('test.functional.testnvim')()
local Screen = require('test.functional.ui.screen')

local describe, it, before_each = t.describe, t.it, t.before_each

describe('terminal scrollback perf', function()
  before_each(function()
    n.clear()
    n.get_session().request_timeout = 120000
    n.command('set laststatus=0 cmdheight=0')
    Screen.new(32, 8)
  end)

  -- Keep these capacities stable for before/after comparisons. Native history
  -- eviction is covered separately by terminal/ghostty_history_spec.lua.
  for _, capacity in ipairs({ 1000, 10000, 50000 }) do
    for _, ansi in ipairs({ false, true }) do
      local label = ansi and 'ANSI' or 'plain'
      it(('feeds %s output into %d full history rows'):format(label, capacity), function()
        local count = 4000
        local result = n.exec_lua(function(limit, colored, lines)
          local api = vim.api
          assert(api.nvim_win_get_width(0) == 32)
          assert(api.nvim_win_get_height(0) == 8)
          local height = api.nvim_win_get_height(0)
          local buf = api.nvim_get_current_buf()
          vim.bo[buf].scrollback = limit
          local channel = api.nvim_open_term(buf, { force_crlf = false })

          local function text(i)
            return ('%06d log output'):format(i)
          end

          local function payload(first, last)
            local records = {}
            for i = first, last do
              records[#records + 1] = colored
                  and ('\027[32m%06d\027[0m log \027[1;34moutput\027[0m\r\n'):format(i)
                or text(i) .. '\r\n'
            end
            return table.concat(records)
          end

          local function await_refresh(last)
            local expected = text(last)
            assert(
              vim.wait(30000, function()
                if api.nvim_buf_line_count(buf) < 2 then
                  return false
                end
                local tail = api.nvim_buf_get_lines(buf, -3, -1, true)
                return tail[1] == expected and tail[2] == ''
              end, 1),
              'terminal output did not reach the buffer'
            )
            vim.cmd 'redraw'
          end

          -- Fill history before timing. The extra lines also warm up eviction
          -- and row-allocation reuse, so all measured lines evict an old row.
          local filled = limit + height - 1 + 256
          api.nvim_chan_send(channel, payload(1, filled))
          await_refresh(filled)
          assert(api.nvim_buf_line_count(buf) == limit + height)

          local data = payload(filled + 1, filled + lines)
          collectgarbage('collect')
          local start = vim.uv.hrtime()
          -- Internal channels parse synchronously. This timing includes the
          -- parser and history callbacks, without PTY or child-process costs.
          api.nvim_chan_send(channel, data)
          local parsed = vim.uv.hrtime()
          -- Separately include the scheduled buffer refresh and editor redraw.
          -- This does not measure RPC transport or a UI client's rendering.
          await_refresh(filled + lines)
          local refreshed = vim.uv.hrtime()

          assert(api.nvim_buf_line_count(buf) == limit + height)
          local first = filled + lines - limit - height + 2
          assert(api.nvim_buf_get_lines(buf, 0, 1, true)[1] == text(first))
          local retained = math.min(lines, limit + height - 1)
          local tail = api.nvim_buf_get_lines(buf, -retained - 2, -2, true)
          assert(#tail == retained)
          for i, line in ipairs(tail) do
            assert(line == text(filled + lines - retained + i))
          end
          return {
            parse_ms = (parsed - start) / 1e6,
            refreshed_ms = (refreshed - start) / 1e6,
          }
        end, capacity, ansi, count)
        print(
          ('\nterminal %s history=%d lines=%d: parse=%.3f ms (%.3f us/line), refreshed=%.3f ms'):format(
            label,
            capacity,
            count,
            result.parse_ms,
            result.parse_ms * 1000 / count,
            result.refreshed_ms
          )
        )
      end)
    end
  end
end)

t.describe('terminal scrollback', function()
  local path

  t.before_each(function()
    n.clear()
    path = t.tmpname()
    local file = assert(io.open(path, 'wb'))
    for i = 1, 100000 do
      file:write(('build %06d: compiling source file\n'):format(i))
    end
    assert(file:close())
  end)

  t.after_each(function()
    os.remove(path)
  end)

  for _, limit in ipairs({ 10000, 100000 }) do
    t.it(('drains a build log with %d history rows'):format(limit), function()
      local ms = n.exec_lua(function(file, history)
        vim.o.scrollback = history
        local name = vim.fs.basename(file)
        local argv = vim.fn.has('win32') == 1 and { 'cmd.exe', '/d', '/c', 'type', name }
          or { 'cat', name }
        local status
        local start = vim.uv.hrtime()
        assert(vim.fn.jobstart(argv, {
          cwd = vim.fs.dirname(file),
          term = true,
          on_exit = function(_, rc)
            status = rc
          end,
        }) > 0)
        assert(vim.wait(90000, function()
          return status ~= nil
        end))
        local elapsed = (vim.uv.hrtime() - start) / 1e6
        assert(status == 0, 'terminal job exited with status ' .. tostring(status))
        assert(vim.fn.search('^build 100000:', 'nw') > 0)
        return elapsed
      end, path, limit)
      print(('\nterminal 100k lines (%d scrollback): %.1f ms'):format(limit, ms))
    end)
  end
end)
