local t = require('test.testutil')
local n = require('test.functional.testnvim')()

local describe, it, before_each = t.describe, t.it, t.before_each

describe('typeahead perf', function()
  local first_line = 'line 1 of the buffer with some words in it'

  before_each(function()
    n.clear()
    n.get_session().request_timeout = 60000
    n.exec_lua(function()
      local lines = {}
      for i = 1, 1000 do
        lines[i] = ('line %d of the buffer with some words in it'):format(i)
      end
      vim.api.nvim_buf_set_lines(0, 0, -1, true, lines)
      -- Make CTRL-U one key that deletes the typed text.
      pcall(vim.keymap.del, 'i', '<C-U>')
    end)
  end)

  -- Puts `head .. body:rep(count) .. tail` in the typeahead at once, and
  -- then 16 times as many repetitions, and reports the time per key of
  -- each. The time per key should not depend on the length.
  local function bench(label, how, head, body, tail, count)
    local medians = {}
    for _, reps in ipairs({ count, 16 * count }) do
      local samples, len = {}, 0
      for i = 1, 5 do
        samples[i], len = unpack(n.exec_lua(function(how_, keys, line)
          keys = vim.keycode(keys)
          collectgarbage('collect')
          local start = vim.uv.hrtime()
          if how_ == 'normal' then
            vim.cmd('normal ' .. keys)
          else
            vim.api.nvim_feedkeys(keys, 'xt', false)
          end
          local ns = vim.uv.hrtime() - start
          -- Every key is one byte, and the keys leave the buffer, cursor
          -- and mode as they were.
          assert(vim.api.nvim_get_current_line() == line)
          assert(vim.deep_equal(vim.api.nvim_win_get_cursor(0), { 1, 0 }))
          assert(vim.api.nvim_get_mode().mode == 'n')
          return { ns / #keys, #keys }
        end, how, head .. body:rep(reps) .. tail, first_line))
      end
      local stats = t.bench_report(samples, {
        label = ('%s: %d keys, time per key'):format(label, len),
        unit = 'us',
      })
      medians[#medians + 1] = stats.median
    end
    print(('%s: time per key x%.2f at 16 times the length'):format(label, medians[2] / medians[1]))
  end

  it(':normal', function()
    bench(':normal', 'normal', 'gg0', 'lh', '', 10000)
  end)

  it('nvim_feedkeys() in Normal mode', function()
    bench('nvim_feedkeys() in Normal mode', 'feedkeys', 'gg0', 'lh', '', 10000)
  end)

  it('nvim_feedkeys() in Insert mode', function()
    bench('nvim_feedkeys() in Insert mode', 'feedkeys', 'ggi', 'abcdefghij<C-U>', '<Esc>', 2000)
  end)
end)
