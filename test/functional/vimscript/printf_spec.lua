local t = require('test.testutil')
local n = require('test.functional.testnvim')()

local describe, it, setup = t.describe, t.it, t.setup
local clear = n.clear
local eq = t.eq
local pcall_err = t.pcall_err
local eval = n.eval
local fn = n.fn
local api = n.api
local command = n.command

describe('printf()', function()
  setup(clear)

  it('works with zero and %b', function()
    eq('0', fn.printf('%lb', 0))
    eq('0', fn.printf('%llb', 0))
    eq('0', fn.printf('%zb', 0))
  end)
  it('works with one and %b', function()
    eq('1', fn.printf('%b', 1))
    eq('1', fn.printf('%lb', 1))
    eq('1', fn.printf('%llb', 1))
    eq('1', fn.printf('%zb', 1))
  end)
  it('works with 0xff and %b', function()
    eq('11111111', fn.printf('%b', 0xff))
    eq('11111111', fn.printf('%lb', 0xff))
    eq('11111111', fn.printf('%llb', 0xff))
    eq('11111111', fn.printf('%zb', 0xff))
  end)
  it('accepts width modifier with %b', function()
    eq('  1', fn.printf('%3b', 1))
  end)
  it('accepts prefix modifier with %b', function()
    eq('0b1', fn.printf('%#b', 1))
  end)
  it('writes capital B with %B', function()
    eq('0B1', fn.printf('%#B', 1))
  end)
  it('accepts prefix, zero-fill and width modifiers with %b', function()
    eq('0b001', fn.printf('%#05b', 1))
  end)
  it('accepts prefix and width modifiers with %b', function()
    eq('  0b1', fn.printf('%#5b', 1))
  end)
  it('does not write prefix for zero with prefix and width modifier used with %b', function()
    eq('    0', fn.printf('%#5b', 0))
  end)
  it('accepts precision modifier with %b', function()
    eq('00000', fn.printf('%.5b', 0))
  end)
  it('accepts all modifiers with %b at once', function()
    -- zero-fill modifier is ignored when used with left-align
    -- force-sign and add-blank are ignored
    -- use-grouping-characters modifier is ignored always
    eq('0b00011   ', fn.printf("% '+#0-10.5b", 3))
  end)
  it('errors out when %b modifier is used for a list', function()
    eq('Vim(call):E745: Using a List as a Number', pcall_err(command, 'call printf("%b", [])'))
  end)
  it('errors out when %b modifier is used for a float', function()
    eq(
      'Vim(call):E805: Using a Float as a Number',
      pcall_err(command, 'call printf("%b", 3.1415926535)')
    )
  end)
  it('formats a null string as an empty string', function()
    eq('[]', eval([[printf('[%s]', v:_null_string)]]))
    eq('[]', eval([[printf('[%S]', v:_null_string)]]))
    eq('[   ]', eval([[printf('[%3s]', v:_null_string)]]))
    eq('[  |]', eval([[printf('[%-2s|%.1s]', v:_null_string, v:_null_string)]]))
    eq('[]', eval([[printf('[%s]', $NVIM_TEST_PRINTF_UNSET)]]))
  end)
  it('ends the text at a NUL from %c', function()
    eq('a', eval([[printf('a%cb', 0)]]))
    eq('    ', eval([[printf('%5c|', 256)]]))
    eq('', eval([[printf('%-3c|', 512)]]))
    eq(string.rep('x', 30), eval([[printf('%s%c%s', repeat('x', 30), 0, 'y')]]))
    eq(
      'Vim(call):E766: Insufficient arguments for printf()',
      pcall_err(command, [[call printf('%c%d', 0)]])
    )
  end)
  it('reports an error once under :silent!', function()
    local function count_errors(cmd, code)
      local _, count = fn.execute('silent! ' .. cmd):gsub(code, '')
      return count
    end
    eq(1, count_errors([[let g:r = printf('x%dy')]], 'E766:'))
    eq('x0y', api.nvim_get_var('r'))
    eq(1, count_errors([[let g:r = printf('%d', 1, 2)]], 'E767:'))
    eq('1', api.nvim_get_var('r'))
  end)
  it('reads the l modifier as a C long', function()
    -- long has 32 bits on Windows and 64 bits elsewhere.
    local win = t.is_os('win')
    eq(
      win and '1|4294967295|ffffffff|FFFFFFFF|10'
        or '4294967297|18446744073709551615|ffffffffffffffff|FFFFFFFFFFFFFFFF|40000000010',
      eval([[printf('%ld|%lu|%lx|%lX|%lo', 0x100000001, -1, -1, -1, 0x100000008)]])
    )
    eq(
      win and '1|4294967295|10' or '4294967297|18446744073709551615|40000000010',
      eval([[printf('%D|%U|%O', 0x100000001, -1, 0x100000008)]])
    )
    eq(
      win and '2147483647|-2147483648|    7|7    |-0007|0xff|010'
        or '-2147483649|+2147483648|4294967303|4294967303|-4294967303|0x1000000ff|040000000010',
      eval(
        [[printf('%ld|%+ld|%5ld|%-5ld|%05ld|%#lx|%#lo', -0x80000001, 0x80000000, ]]
          .. [[0x100000007, 0x100000007, -0x100000007, 0x1000000ff, 0x100000008)]]
      )
    )
    eq(
      win and '2 1' or '8589934594 4294967297',
      eval([[printf('%2$ld %1$ld', 0x100000001, 0x200000002)]])
    )
  end)
  it('keeps 64 bits without a modifier or with ll', function()
    eq(
      '4294967297|18446744073709551615|ffffffffffffffff|4294967297|18446744073709551615',
      eval([[printf('%d|%u|%x|%lld|%llu', 0x100000001, -1, -1, 0x100000001, -1)]])
    )
    eq('-32767|65535', eval([[printf('%hd|%hu', 0x18001, -1)]]))
    eq(
      'Vim(echo):E684: List index out of range: 4294967297',
      pcall_err(command, 'echo [1][0x100000001]')
    )
  end)
  it('works with %p correctly', function()
    local null_ret = nil
    local seen_rets = {}
    -- Collect all args in an array to avoid possible allocation of the same
    -- address after freeing unreferenced values.
    api.nvim_set_var('__args', {})
    local function check_printf(expr, is_null)
      command('call add(__args, ' .. expr .. ')')
      command('let __result = printf("%p", __args[-1])')
      local id_ret = eval('id(__args[-1])')
      eq(id_ret, api.nvim_get_var('__result'))
      if is_null then
        if null_ret then
          eq(null_ret, id_ret)
        else
          null_ret = id_ret
        end
      else
        eq(nil, seen_rets[id_ret])
        seen_rets[id_ret] = expr
      end
      api.nvim_del_var('__result')
    end
    check_printf('v:_null_string', true)
    check_printf('v:_null_list', true)
    check_printf('v:_null_dict', true)
    check_printf('v:_null_blob', true)
    check_printf('[]')
    check_printf('{}')
    check_printf('0z')
    check_printf('function("tr", ["a"])')
  end)
end)
