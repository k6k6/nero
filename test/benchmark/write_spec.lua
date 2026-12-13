local n = require('test.functional.testnvim')()
local t = require('test.testutil')

local describe, it, before_each = t.describe, t.it, t.before_each

describe(':write', function()
  before_each(n.clear)

  --- Writes 300,000 lines to `target` seven times.
  local function bench(label, target, fileformat, fileencoding, codepoints)
    local samples = n.exec_lua(function(target_, fileformat_, fileencoding_, codepoints_)
      local words = 'delta alpha gamma qux beta retry server gamma delta cache timeout'
      if codepoints_ then
        local chars = {} --- @type string[]
        for _, cp in ipairs(codepoints_) do
          chars[#chars + 1] = vim.fn.nr2char(cp)
        end
        words = table.concat(chars)
      end
      local lines = {} --- @type string[]
      for i = 1, 300000 do
        if codepoints_ then
          lines[i] = ('%06d %s ascii text and more words %d'):format(i, words, i % 97)
        else
          lines[i] = ('2026-11-28T12:00:00.000Z [INFO] worker-%d id=%d %s'):format(i % 8, i, words)
        end
      end
      vim.api.nvim_buf_set_lines(0, 0, -1, true, lines)
      vim.o.fileformat = fileformat_
      vim.o.fileencoding = fileencoding_
      vim.o.writebackup = false
      vim.o.fsync = false
      local fname = target_ or vim.fn.tempname()
      local samples = {} --- @type number[]
      for i = 1, 7 do
        local t0 = vim.uv.hrtime()
        vim.cmd('silent write! ' .. vim.fn.fnameescape(fname))
        samples[i] = vim.uv.hrtime() - t0
      end
      if not target_ then
        os.remove(fname)
      end
      return samples
    end, target, fileformat, fileencoding or '', codepoints)
    t.bench_report(samples, { label = label })
  end

  local null = t.is_os('win') and 'NUL' or '/dev/null'

  it('300000 lines to a file', function()
    bench(':write 300000 lines to a file', false, 'unix')
  end)

  it('300000 lines to the null device', function()
    bench(':write 300000 lines to the null device', null, 'unix')
  end)

  it('300000 dos lines to the null device', function()
    bench(':write 300000 dos lines to the null device', null, 'dos')
  end)

  it('300000 lines to the null device as latin1', function()
    bench(':write 300000 lines to the null device as latin1', null, 'unix', 'latin1')
  end)

  it('300000 lines to the null device as utf-16le', function()
    bench(':write 300000 lines to the null device as utf-16le', null, 'unix', 'utf-16le')
  end)

  for _, case in ipairs({
    { 'cp932', { 0x65e5, 0x672c, 0x8a9e, 0x20, 0x6f22, 0x5b57 } },
    { 'cp1251', { 0x41f, 0x440, 0x438, 0x432, 0x435, 0x442, 0x20, 0x43c, 0x438, 0x440 } },
    { 'cp1255', { 0x5e9, 0x5dc, 0x5d5, 0x5dd, 0x20, 0x5e2, 0x5d5, 0x5dc, 0x5dd } },
    { 'koi8-r', { 0x41f, 0x440, 0x438, 0x432, 0x435, 0x442, 0x20, 0x43c, 0x438, 0x440 } },
  }) do
    local encoding, codepoints = case[1], case[2]
    it('300000 mixed lines to a file as ' .. encoding, function()
      bench(
        ':write 300000 mixed lines to a file as ' .. encoding,
        false,
        'unix',
        encoding,
        codepoints
      )
    end)
  end
end)
