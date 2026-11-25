local t = require('test.testutil')
local n = require('test.functional.testnvim')()

local describe, it, before_each = t.describe, t.it, t.before_each
local api, eq, exec_lua = n.api, t.eq, n.exec_lua

describe(':terminal libghostty-vt compatibility extensions', function()
  before_each(function()
    n.clear()
    t.skip(
      n.fn.has('ghostty-vt-compat') == 0,
      'requires the libghostty-vt Nero compatibility patch'
    )
    n.command('set laststatus=0 cmdheight=0')
  end)

  it('rebuilds pruned primary history while alternate is active', function()
    local width, height = 1000, 101
    -- No UI is needed: narrowing this screen produces enough history to evict
    -- a native page and invalidate the adapter's last mirrored row.
    local buf, win, chan = unpack(exec_lua(function(cols, rows)
      vim.o.columns = cols
      vim.o.lines = rows + 2
      local buffer = vim.api.nvim_create_buf(false, true)
      local window = vim.api.nvim_open_win(buffer, true, {
        relative = 'editor',
        row = 0,
        col = 0,
        width = cols,
        height = rows,
        style = 'minimal',
      })
      vim.bo[buffer].scrollback = 100000
      return { buffer, window, vim.api.nvim_open_term(buffer, { force_crlf = false }) }
    end, width, height))
    eq(width, api.nvim_win_get_width(win))
    local old_row = 'Z' .. string.rep('x', width - 2)
    api.nvim_chan_send(
      chan,
      (old_row .. '\r\n'):rep(2) .. ('A' .. string.rep('x', width - 2) .. '\r\n'):rep(height - 1)
    )
    t.retry(nil, nil, function()
      eq(height + 2, api.nvim_buf_line_count(buf))
      eq({ old_row, old_row }, api.nvim_buf_get_lines(buf, 0, 2, true))
    end)

    local function expect_alternate(first, second)
      t.retry(nil, nil, function()
        local count = api.nvim_buf_line_count(buf)
        eq({ first, second }, api.nvim_buf_get_lines(buf, count - height, count - height + 2, true))
      end)
    end

    api.nvim_chan_send(chan, '\027[?1049h\027[HQ\027[2;1HR')
    expect_alternate('Q', 'R')
    api.nvim_win_set_config(win, { width = 1 })
    t.retry(nil, nil, function()
      eq(
        true,
        exec_lua(function(buffer, rows)
          local lines = vim.api.nvim_buf_get_lines(buffer, 0, -1, true)
          if #lines <= rows + 2 then
            return false
          end
          for _, line in ipairs(lines) do
            if #line > 1 or line:find('Z', 1, true) then
              return false
            end
          end
          return true
        end, buf, height)
      )
    end)
    expect_alternate('Q', 'R')

    local history_count = api.nvim_buf_line_count(buf) - height
    exec_lua(function(buffer, count)
      _G.primary_history = vim.api.nvim_buf_get_lines(buffer, 0, count, true)
    end, buf, history_count)
    api.nvim_chan_send(chan, '\027[3JX')
    expect_alternate('Q', 'X')
    local function expect_primary_history()
      eq(history_count + height, api.nvim_buf_line_count(buf))
      eq(
        true,
        exec_lua(function(buffer, count)
          return vim.deep_equal(
            _G.primary_history,
            vim.api.nvim_buf_get_lines(buffer, 0, count, true)
          )
        end, buf, history_count)
      )
    end
    expect_primary_history()

    api.nvim_chan_send(chan, '\027[?1049l')
    t.retry(nil, nil, function()
      expect_primary_history()
      local active = api.nvim_buf_get_lines(buf, history_count, -1, true)
      eq('', active[#active])
      for _, line in ipairs(active) do
        t.ok(line == 'A' or line == 'x' or line == '')
      end
    end)
    api.nvim_chan_send(chan, '\027[3J')
    t.retry(nil, nil, function()
      eq(height, api.nvim_buf_line_count(buf))
    end)
  end)
end)
