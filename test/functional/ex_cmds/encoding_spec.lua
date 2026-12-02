local t = require('test.testutil')
local describe, it, before_each = t.describe, t.it, t.before_each
local pcall_err = t.pcall_err
local n = require('test.functional.testnvim')()

local clear, feed = n.clear, n.feed
local eq, neq, eval = t.eq, t.neq, n.eval

describe('&encoding', function()
  before_each(function()
    clear()
    -- sanity check: tests should run with encoding=utf-8
    eq('utf-8', eval('&encoding'))
    eq(3, eval('strwidth("Bär")'))
  end)

  it('cannot be changed after setup', function()
    t.matches('E519%:', t.pcall_err(n.command, 'set encoding=latin1'))
    eq('utf-8', eval('&encoding'))
    -- check nvim is still in utf-8 mode
    eq(3, eval('strwidth("Bär")'))
  end)

  it('cannot be changed before startup', function()
    clear('--cmd', 'set enc=latin1')
    -- error message expected
    feed('<cr>')
    neq(nil, string.find(eval('v:errmsg'), '^E519:'))
    eq('utf-8', eval('&encoding'))
    eq(3, eval('strwidth("Bär")'))
  end)

  it('can be set to utf-8 without error', function()
    n.command('set encoding=utf-8')
    eq('', eval('v:errmsg'))

    clear('--cmd', 'set enc=utf-8')
    eq('', eval('v:errmsg'))
  end)
end)

describe("'fileencoding'", function()
  before_each(clear)

  it('keeps the 8bit-/2byte- prefix unless the name is known', function()
    local expected = {
      ['8bit-latin1'] = 'latin1',
      ['8BIT_Latin_1'] = 'latin1',
      ['8bit-ansi'] = 'latin1',
      ['8bit-cp437'] = 'cp437',
      ['2byte-cp932'] = 'cp932',
      ['8bit-cp1252'] = '8bit-cp1252',
      ['8bit-microsoft-cp1252'] = '8bit-cp1252',
      ['8bit-iso8859-16'] = '8bit-iso-8859-16',
      ['2byte-big5hkscs'] = '2byte-big5hkscs',
      ['8BIT_Foo'] = '8bit-foo',
    }
    local actual = {}
    for name in pairs(expected) do
      n.command('setlocal fileencoding=' .. name)
      actual[name] = eval('&fileencoding')
    end
    eq(expected, actual)
  end)
end)
