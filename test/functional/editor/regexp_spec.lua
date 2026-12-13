local t = require('test.testutil')
local n = require('test.functional.testnvim')()
local Screen = require('test.functional.ui.screen')

local describe, it, before_each = t.describe, t.it, t.before_each
local eq = t.eq

describe('regexp engine', function()
  before_each(n.clear)

  it('keeps capture priority and empty branches when filtering alternative starts', function()
    for _, engine in ipairs({ 0, 1, 2 }) do
      eq(
        {
          { { '}', 5, 6 }, { '}', '', '}' } },
          { { 'a', 5, 6 }, { 'a', '', 'a', '' } },
          { { '', 0, 0 }, { '', '', '' } },
          { { 'A', 2, 3 }, { 'A', 'A', '' } },
          { { 'b', 4, 5 }, { 'b', '', 'b' } },
        },
        n.exec_lua(function(re)
          vim.o.ignorecase = true
          local cases = {
            { 'skip } tail', [[\C\({\)\|\(}\)]], 3 },
            { 'skip ab tail', [[\C\(ax\)\|\(a\)\|\(b\)]], 4 },
            { 'skip b tail', [[\C\(a*\)\|\(b\)]], 3 },
            { 'xxAb', [[\c\(a\)\|\(b\)]], 3 },
            { 'xxABb', [[\C\(a\)\|\(b\)]], 3 },
          }
          local out = {}
          for _, case in ipairs(cases) do
            local pattern = [[\%#=]] .. re .. case[2]
            out[#out + 1] = {
              vim.fn.matchstrpos(case[1], pattern),
              vim.list_slice(vim.fn.matchlist(case[1], pattern), 1, case[3]),
            }
          end
          return out
        end, engine)
      )
    end
  end)

  it('preserves NFA matching at non-ASCII text before alternative starts', function()
    eq(
      { { 3, 4 }, { 3, 4 }, { 4, 5 }, { 7, 9 }, { 7, 8 }, { 7, 10 } },
      n.exec_lua(function()
        local out = {}
        for _, case in ipairs({
          { 'a\204\129{', [[\C\({\)\|\(}\)]] },
          { '{\204\129}', [[\C\({\)\|\(}\)]] },
          { 'a\226\128\141{', [[\C\({\)\|\(}\)]] },
          -- Preserve the existing NFA policy for malformed text (issue #341).
          { 'prefix \193\187', [[\C\({\)\|\(}\)]] },
          { 'prefix K', [[\c\(k\)\|\(s\)]] },
          { 'prefix \226\132\170', [[\c\(k\)\|\(s\)]] },
        }) do
          local pattern = [[\%#=2]] .. case[2]
          out[#out + 1] = {
            vim.fn.match(case[1], pattern),
            vim.fn.matchend(case[1], pattern),
          }
        end
        return out
      end)
    )
  end)

  it('filters alternative starts in parallel buffer searches without losing matches', function()
    eq(
      { 6000, 6000, 6000 },
      n.exec_lua(function()
        local lines = {}
        for i = 1, 9000 do
          lines[i] = 'ordinary prefix ' .. ({ '{', '}', 'neither' })[(i - 1) % 3 + 1]
        end
        vim.api.nvim_buf_set_lines(0, 0, -1, false, lines)
        vim.api.nvim_buf_set_name(0, 'start-hints')
        vim.g.found = 0
        vim.cmd([[g/\C\({\)\|\(}\)/let g:found += 1]])
        local found = vim.g.found
        vim.cmd([[silent vimgrep /\C\({\)\|\(}\)/j %]])
        local matches = #vim.fn.getqflist()
        vim.cmd([[silent %s/\C\({\)\|\(}\)/\=submatch(1) == '{' ? 'open' : 'close'/]])
        local changed = 0
        for _, line in ipairs(vim.api.nvim_buf_get_lines(0, 0, -1, false)) do
          if line == 'ordinary prefix open' or line == 'ordinary prefix close' then
            changed = changed + 1
          end
        end
        return { found, matches, changed }
      end)
    )
  end)

  it('matches unset groups, multi-line backreferences and multibyte repeats', function()
    for _, engine in ipairs({ 1, 2 }) do
      eq(
        {
          unset_backref = { 'b', 0, 1 },
          backref_past_last_line = { 0, 0 },
          multiline_backref = { 1, 2 },
          unset_submatch_string = "['', [], 'b']",
          unset_submatch_buffer = { "['', [], 'b']" },
          multibyte_repeat_ic = 'ÉéÉ',
        },
        n.exec_lua(function(p)
          local fn, api = vim.fn, vim.api
          local function search(lines, pat)
            api.nvim_buf_set_lines(0, 0, -1, false, lines)
            return fn.searchpos(p .. pat, 'cnw')
          end
          local show = [[\=string([submatch(1), submatch(1, 1), submatch(2)])]]
          local r = {}
          r.unset_backref = fn.matchstrpos('b', p .. [[\(a\)\=b\1]])
          r.backref_past_last_line = search({ 'xb', 'cb' }, [[\(b\nc\)\1]])
          r.multiline_backref = search({ 'xb', 'cb', 'c' }, [[\(b\nc\)\1]])
          r.unset_submatch_string = fn.substitute('ab', p .. [[\(x\)\=a\(b\)]], show, '')
          api.nvim_buf_set_lines(0, 0, -1, false, { 'ab' })
          vim.cmd('silent s/' .. p .. [[\(x\)\=a\(b\)/]] .. show .. '/')
          r.unset_submatch_buffer = api.nvim_buf_get_lines(0, 0, -1, false)
          r.multibyte_repeat_ic = fn.matchstr('xÉéÉy', p .. [[\cé\+]])
          return r
        end, [[\%#=]] .. engine)
      )
    end
  end)

  it('substitutes multi-line submatches and escaped text in both engines', function()
    for _, engine in ipairs({ 1, 2 }) do
      eq(
        {
          multiline_submatch_upper = { 'a[1', 'B2', 'C3', 'D]4' },
          escaped_backslash_and_cr = { [[<x\y>]], '[a\rb]' },
        },
        n.exec_lua(function(p)
          local function sub(lines, ...)
            vim.api.nvim_buf_set_lines(0, 0, -1, false, lines)
            for _, cmd in ipairs({ ... }) do
              vim.cmd('silent ' .. cmd)
            end
            return vim.api.nvim_buf_get_lines(0, 0, -1, false)
          end
          local r = {}
          r.multiline_submatch_upper =
            sub({ 'a1', 'b2', 'c3', 'd4' }, '1s/' .. p .. [[\(1\nb2\nc3\nd\)/[\U\1]/]])
          r.escaped_backslash_and_cr =
            sub({ [[x\y]], 'a\rb' }, '1s/' .. p .. [[x\\y/<&>/]], '2s/' .. p .. [[a\rb/[&]/]])
          return r
        end, [[\%#=]] .. engine)
      )
    end
  end)

  it('reads submatch() from the substituted buffer after a search elsewhere', function()
    eq(
      'x1',
      n.exec_lua(function()
        vim.api.nvim_buf_set_lines(0, 0, -1, false, { 'x1' })
        vim.cmd('new')
        vim.api.nvim_buf_set_lines(0, 0, -1, false, { 'y2' })
        vim.g.other = vim.fn.win_getid()
        vim.cmd('wincmd p')
        vim.cmd([[silent s/x/\=win_execute(g:other, 'call search("y")') .. submatch(0)/]])
        return vim.api.nvim_get_current_line()
      end)
    )
  end)

  it('resolves \\z( \\) captures in syntax regions in both engines', function()
    for _, engine in ipairs({ 1, 2 }) do
      eq(
        {
          nested = { 'Z', 'Z', 'Z', 'Z', 'Z', '' },
          failed_atomic = { 'Z', '', 'Z', '' },
        },
        n.exec_lua(function(re)
          vim.o.regexpengine = re
          local function names(lines, region)
            vim.cmd('syntax on | syntax clear')
            vim.api.nvim_buf_set_lines(0, 0, -1, false, lines)
            vim.cmd('syntax region Z ' .. region)
            local r = {}
            for lnum = 1, #lines do
              r[lnum] = vim.fn.synIDattr(vim.fn.synID(lnum, 1, 0), 'name')
            end
            return r
          end
          return {
            nested = names(
              { '<a>', 'x', '</b>', 'y', '</a>', 'z' },
              [[start="<\z(\w\+\)>" end="</\z1>"]]
            ),
            -- The first branch captures "a" and fails, so the region has no \z1 and ends at once.
            failed_atomic = names({ 'a', 'b', 'a', 'c' }, [[start="\z(a\)\@>x\|a" end="\z1"]]),
          }
        end, engine)
      )
    end
  end)

  it('applies buffer keywords and case flags on parallel :global and :vimgrep', function()
    eq(
      {
        keyword_dash_global = 45,
        keyword_dash_vimgrep = 45,
        keyword_default_global = 90,
        ignorecase = 90,
        ignorecase_with_C = 45,
        noignorecase_with_c = 90,
      },
      n.exec_lua(function()
        -- More than 8192 lines selects the parallel :global and :vimgrep scan.
        local lines = {}
        for i = 1, 9000 do
          lines[i] = i % 200 == 0 and 'x foo-bar' or i % 200 == 100 and 'x FOO bar' or 'filler'
        end
        vim.api.nvim_buf_set_lines(0, 0, -1, false, lines)
        vim.api.nvim_buf_set_name(0, 'Xregexp_parallel')
        local function count(pat)
          vim.g.n = 0
          vim.cmd('silent g/' .. pat .. '/let g:n += 1')
          return vim.g.n
        end
        local r = {}
        vim.cmd('setlocal iskeyword+=-')
        r.keyword_dash_global = count([[\<bar\>]])
        vim.cmd([[silent vimgrep /\<bar\>/j %]])
        r.keyword_dash_vimgrep = #vim.fn.getqflist()
        vim.cmd('setlocal iskeyword-=-')
        r.keyword_default_global = count([[\<bar\>]])
        vim.o.ignorecase = true
        r.ignorecase = count([[\<foo\>]])
        r.ignorecase_with_C = count([[\C\<foo\>]])
        vim.o.ignorecase = false
        r.noignorecase_with_c = count([[\c\<foo\>]])
        return r
      end)
    )
  end)

  it('maps case outside ASCII the same way on parallel :global and :vimgrep', function()
    -- The C locale does not change case mapping, which uses built-in tables.
    n.clear({ env = { LANG = 'C', LC_ALL = 'C' } })
    -- More than 8192 lines selects the parallel :global and :vimgrep scan.
    for _, len in ipairs({ 1, 2250 }) do
      eq(
        {
          global_lower = { ['éa'] = len, ['𐐨a'] = len },
          global_upper = { ['Éa'] = len, ['𐐀a'] = len },
          vimgrep_lower = { ['éa'] = len, ['𐐨a'] = len },
          vimgrep_upper = { ['Éa'] = len, ['𐐀a'] = len },
        },
        n.exec_lua(function()
          local lines = {}
          for i = 1, len do
            vim.list_extend(lines, { 'éa', 'Éa', '𐐀a', '𐐨a' })
          end
          vim.api.nvim_buf_set_lines(0, 0, -1, false, lines)
          vim.api.nvim_buf_set_name(0, 'Xregexp_parallel_case')
          local function tally(texts)
            local r = {}
            for _, text in ipairs(texts) do
              r[text] = (r[text] or 0) + 1
            end
            return r
          end
          local r = {}
          for _, class in ipairs({ 'lower', 'upper' }) do
            local pat = '^[[:' .. class .. ':]]a$'
            vim.g.m = {}
            vim.cmd('silent g/' .. pat .. '/let g:m += [getline(".")]')
            r['global_' .. class] = tally(vim.g.m)
            vim.cmd('silent vimgrep /' .. pat .. '/j %')
            r['vimgrep_' .. class] = tally(vim.tbl_map(function(e)
              return e.text
            end, vim.fn.getqflist()))
          end
          return r
        end)
      )
    end
  end)

  it('combines Lam and Alef the same way on parallel :global and :vimgrep', function()
    for _, len in ipairs({ 1, 9000 }) do
      eq(
        {
          arabicshape = { global = len, vimgrep = len },
          noarabicshape = { global = 0, vimgrep = 0 },
        },
        n.exec_lua(function()
          -- More than 8192 lines selects the parallel :global and :vimgrep scan.
          -- U+0644 ARABIC LETTER LAM and U+0627 ARABIC LETTER ALEF are one character with
          -- 'arabicshape', which "." matches.
          vim.api.nvim_buf_set_lines(0, 0, -1, false, vim.fn['repeat']({ 'لاx' }, len))
          vim.api.nvim_buf_set_name(0, 'Xregexp_parallel_arabic')
          local r = {}
          for _, opt in ipairs({ 'arabicshape', 'noarabicshape' }) do
            vim.cmd('set ' .. opt)
            vim.g.n = 0
            vim.cmd('silent! g/^.x$/let g:n += 1')
            vim.fn.setqflist({}, 'f')
            vim.cmd('silent! vimgrep /^.x$/j %')
            r[opt] = { global = vim.g.n, vimgrep = #vim.fn.getqflist() }
          end
          return r
        end)
      )
    end
  end)

  it('ends empty loops after zero-width NFA states', function()
    eq(
      {
        eol_star_search = 1,
        bol_group_repeat = { '', '' },
      },
      n.exec_lua(function()
        vim.api.nvim_buf_set_lines(0, 0, -1, false, { 'x' })
        local r = {}
        -- The timeout turns a hang into a failure.
        r.eol_star_search = vim.fn.search([[\%#=2x\_$*]], 'nw', 0, 10000)
        r.bol_group_repeat = vim.list_slice(vim.fn.matchlist('x', [[\%#=2^\(\s*\)\+]]), 1, 2)
        return r
      end)
    )
  end)

  it('fails when the NFA thread lists outgrow maxmempattern', function()
    eq(
      'E363',
      n.exec_lua(function()
        local pat = [[\%#=2\(a*\)\(a*\)\(a*\)\1\2\3x]]
        local ok, err = pcall(vim.fn.matchlist, ('a'):rep(12), pat)
        return ok and 'no error' or tostring(err):match('E%d+')
      end)
    )
  end)

  it('reports E363 from a parallel :global as from a serial one', function()
    for _, engine in ipairs({ 0, 2 }) do
      -- More than 8192 lines selects the parallel scan; a small 'maxmempattern' gives up sooner.
      local p = n.spawn_wait(
        '-c',
        'set maxmempattern=1 regexpengine='
          .. engine
          .. [[ | call setline(1, repeat([',n'], 10000))]],
        '-c',
        [[let g:n = 0 | silent! global/\v((n||<)+);/let g:n += 1]],
        '-c',
        'echo g:n v:errmsg',
        '+qa!'
      )
      eq("0 E363: Pattern uses more memory than 'maxmempattern'", p.stderr)
      eq(0, p.status)
    end
  end)

  it('stops a loop pass at a zero-width state it passed at the same position', function()
    for _, engine in ipairs({ 1, 2 }) do
      eq(
        {
          lookahead = { 'A', 'A' },
          lookbehind = { 'A', 'A' },
          word_end = { 'A', 'A' },
        },
        n.exec_lua(function(p)
          local function ml(str, pat)
            return vim.list_slice(vim.fn.matchlist(str, p .. pat), 1, 2)
          end
          local r = {}
          r.lookahead = ml('Ab', [[\(\u\=\*\@!\)*]])
          r.lookbehind = ml('Ab', [[\(\u\=\%(x\)\@<!\)*]])
          r.word_end = ml('A b', [[\(\u\=\>\)*]])
          return r
        end, [[\%#=]] .. engine)
      )
    end
  end)

  it('moves back after a backreference to a group that ends before it starts', function()
    eq(
      { string = { 'ax', 'a' }, buffer = '[ax|a]xx' },
      n.exec_lua(function()
        -- The look-behind lets \1 appear inside its own group. In the second pass the group
        -- starts after the end it kept from the first pass.
        local pat = [[\%#=1\%(\(a\|\1\)x\)*\%(q\)\@<!]]
        vim.api.nvim_buf_set_lines(0, 0, -1, false, { 'axxx' })
        vim.cmd('s/' .. pat .. [[/[&|\1]/]])
        return {
          string = vim.list_slice(vim.fn.matchlist('axxx', pat), 1, 2),
          buffer = vim.api.nvim_get_current_line(),
        }
      end)
    )
  end)

  it('finds matches after \\@> in both engines', function()
    for _, engine in ipairs({ 1, 2 }) do
      eq(
        {
          one_char_atom = { 'x-0', '' },
          group_before_atom = { 'x-0', 'x' },
          submatch_before_atom = { '', 'b' },
        },
        n.exec_lua(function(p)
          local function ml(str, pat)
            return vim.list_slice(vim.fn.matchlist(str, p .. pat), 1, 2)
          end
          local r = {}
          r.one_char_atom = ml('ax-0', [[.b\=.\@>0]])
          r.group_before_atom = ml('abx-0', [[\(.b\=\).\@>0]])
          r.submatch_before_atom = ml('Ab-', [[\a\=\(\a\)\=.\@>\zs]])
          return r
        end, [[\%#=]] .. engine)
      )
    end
  end)

  it('finds matches after a \\@> that spans lines in both engines', function()
    for _, engine in ipairs({ 1, 2 }) do
      eq(
        {
          blocks = { 6, 1, 9, 3 },
          two_lines = { 1, 2, 2, 2 },
          from_line_end = { 1, 1, 2, 2 },
          to_line_start = { 1, 2, 2, 1 },
          empty_line = { 1, 2, 3, 2 },
        },
        n.exec_lua(function(p)
          -- Where the first match starts and ends.
          local function pos(lines, pat)
            vim.api.nvim_buf_set_lines(0, 0, -1, false, lines)
            vim.api.nvim_win_set_cursor(0, { 1, 0 })
            local s = vim.fn.searchpos(p .. pat, 'cW')
            vim.api.nvim_win_set_cursor(0, { 1, 0 })
            local e = vim.fn.searchpos(p .. pat, 'ceW')
            return { s[1], s[2], e[1], e[2] }
          end
          return {
            -- vim/vim#3651: the block without MIDDLE.
            blocks = pos(
              { 'BEGIN', 'some', 'MIDDLE', 'stuff', 'END', 'BEGIN', 'other', 'stuff', 'END' },
              [[\%(BEGIN\_.\{-}\%(MIDDLE\|END\)\)\@>\%(END\)\@<=]]
            ),
            two_lines = pos({ 'xa', 'by' }, [[\(a\nb\)\@>y]]),
            from_line_end = pos({ 'x', 'by' }, [[x\(\nb\)\@>y]]),
            to_line_start = pos({ 'xa', 'b' }, [[\(a\n\)\@>b]]),
            empty_line = pos({ 'xa', '', 'by' }, [[\(a\n\nb\)\@>y]]),
          }
        end, [[\%#=]] .. engine)
      )
    end
  end)

  it('prefers the first matching alternative in both engines', function()
    for _, engine in ipairs({ 1, 2 }) do
      eq(
        {
          negative_lookbehind = { '', 0, 0 },
          negative_lookahead = { '', 0, 0 },
        },
        n.exec_lua(function(p)
          local r = {}
          r.negative_lookbehind = vim.fn.matchstrpos('A', p .. [[\%(x\)\@<!\|\i\?]])
          r.negative_lookahead = vim.fn.matchstrpos('A', p .. [[\%(x\)\@!\|\i\?]])
          return r
        end, [[\%#=]] .. engine)
      )
    end
  end)

  it('applies \\zs and \\ze inside look-arounds and \\@> in both engines', function()
    for _, engine in ipairs({ 1, 2 }) do
      eq(
        {
          atomic_ze = { 'a', 0, 1 },
          atomic_zs = { ' ', 2, 3 },
          lookahead_ze = { 'foo', 0, 3 },
          lookahead_zs = { 'bar', 3, 6 },
          lookbehind_ze = { '', 1, 1 },
          lookbehind_zs = { 'ab', 0, 2 },
          buffer_atomic_ze = { 'a', 0 },
        },
        n.exec_lua(function(p)
          local function pos(str, pat)
            return vim.fn.matchstrpos(str, p .. pat)
          end
          local r = {}
          r.atomic_ze = pos('abc', [[\(a\zeb\)\@>c]])
          r.atomic_zs = pos('x0 ', [[\(.\zs\)\@>\s]])
          r.lookahead_ze = pos('foobar', [[\(foo\zebar\)\@=foobar]])
          r.lookahead_zs = pos('foobar', [[\(foo\zsbar\)\@=foobar]])
          r.lookbehind_ze = pos('b ', [[\(b\ze\)\@<= ]])
          r.lookbehind_zs = pos('ab', [[\(\zsa\)\@<=b]])
          vim.api.nvim_buf_set_lines(0, 0, -1, false, { 'abc' })
          local m = vim.fn.matchbufline('', p .. [[\(a\zeb\)\@>c]], 1, 1)[1]
          r.buffer_atomic_ze = { m.text, m.byteidx }
          return r
        end, [[\%#=]] .. engine)
      )
    end
  end)

  it('substitutes matches that \\zs or \\ze puts before the search column', function()
    for _, engine in ipairs({ 1, 2 }) do
      eq(
        {
          string_ends_at_column = 'Xb',
          string_starts_before = 'XXX',
          buffer_starts_before = 'XXX',
          buffer_ends_before = 'Xbc',
          -- The second match starts inside the first replacement: it replaces only "c".
          buffer_changes = { '--dXYZ', 3, { { 0, 2, 1 }, { 1, 1, 1 } } },
        },
        n.exec_lua(function(p)
          local api = vim.api
          local function sub_line(line, pat)
            api.nvim_buf_set_lines(0, 0, -1, false, { line })
            vim.cmd('silent s/' .. p .. pat .. '/X/g')
            return api.nvim_get_current_line()
          end
          local r = {}
          r.string_ends_at_column = vim.fn.substitute('ab', p .. [[\(\zsa\)\@<=]], 'X', 'g')
          r.string_starts_before = vim.fn.substitute('abcd', p .. [[\(\zs.\)\@<=.]], 'X', 'g')
          r.buffer_starts_before = sub_line('abcd', [[\(\zs.\)\@<=.]])
          r.buffer_ends_before = sub_line('abc', [[\(\zs.\ze.\)\@<=]])
          api.nvim_buf_set_lines(0, 0, -1, false, { 'abcdXYZ' })
          local ns = api.nvim_create_namespace('')
          local mark = api.nvim_buf_set_extmark(0, ns, 0, 4, {})
          local changes = {}
          api.nvim_buf_attach(0, false, {
            on_bytes = function(_, _, _, _, col, _, _, old_col, _, _, new_col)
              table.insert(changes, { col, old_col, new_col })
            end,
          })
          vim.cmd('silent s/' .. p .. [[\(\zs.\)\@<=[bc]/-/g]])
          r.buffer_changes = {
            api.nvim_get_current_line(),
            api.nvim_buf_get_extmark_by_id(0, ns, mark, {})[2],
            changes,
          }
          return r
        end, [[\%#=]] .. engine)
      )
    end
  end)

  it('highlights matches that \\zs or \\ze in a look-behind puts before the search', function()
    local screen = Screen.new(20, 4)
    n.exec_lua(function()
      vim.api.nvim_buf_set_lines(0, 0, -1, false, { 'abc', 'abc', 'abc' })
      vim.fn.setreg('/', [[\(\zs.\ze.\)\@<=]])
      vim.v.hlsearch = 1
    end)
    screen:expect([[
      {10:^ab}c                 |
      {10:ab}c                 |*2
                          |
    ]])
    n.exec_lua(function()
      vim.api.nvim_buf_set_lines(0, 0, -1, false, { 'abcd', 'abcd', 'abcd' })
      vim.o.cpoptions = vim.o.cpoptions:gsub('c', '')
      vim.fn.setreg('/', [[\(\zs.\)\@<=.]])
      vim.v.hlsearch = 1
    end)
    screen:expect([[
      {10:^abcd}                |
      {10:abcd}                |*2
                          |
    ]])
  end)
  it('reports submatches only from the path that matched in both engines', function()
    for _, engine in ipairs({ 1, 2 }) do
      eq(
        {
          atomic_alternative = { 'b', '' },
          atomic_then_alternative = { 'aaaa', '' },
          postponed_lookbehind = { 'abc', 'a', 'b' },
          postponed_lookahead = { 'abc', 'a', 'b', 'c' },
          negative_lookahead = { '', '', '' },
          failed_negative_lookahead = { 'ab', 'a', '' },
          failed_lookbehind = { 'b', '', '', 'b' },
          failed_branch_ze = { 'b' },
        },
        n.exec_lua(function(p)
          local function ml(str, pat, count)
            return vim.list_slice(vim.fn.matchlist(str, p .. pat), 1, count)
          end
          local r = {}
          r.atomic_alternative = ml('ab', [[\(a\)\@>x\|b]], 2)
          r.atomic_then_alternative = ml('aaaa', [[\(a*\)\@>a\|a\+]], 2)
          r.postponed_lookbehind = ml('abc', [[\(a\)b\(b\)\@<=c]], 3)
          r.postponed_lookahead = ml('abc', [[\(a\)\(b\)\(c\)\@=c]], 4)
          r.negative_lookahead = ml('0', [[\(\(\d\)\@>0\)\@!]], 3)
          r.failed_negative_lookahead = ml('ab', [[\(\(a\)\@!\|a\)b]], 3)
          r.failed_lookbehind = ml('ab', [[\(x\)\@<=\(b\)\|\(b\)]], 4)
          r.failed_branch_ze = ml('xb', [[\(x\@>c\|\ze\&a\)\|b]], 1)
          return r
        end, [[\%#=]] .. engine)
      )
    end
  end)

  it('matches a long grapheme cluster as one character in both engines', function()
    for _, engine in ipairs({ 1, 2 }) do
      eq(
        { group_lengths = { 82, 1 }, chars = 2 },
        n.exec_lua(function(p)
          -- "a" with 40 combining acute accents is one character of 81 bytes.
          local s = 'a' .. string.rep('\204\129', 40) .. 'b'
          local m = vim.fn.matchlist(s, p .. [[^.\(.\)]])
          return {
            group_lengths = { #m[1], #m[2] },
            chars = vim.fn.strchars(vim.fn.substitute(s, p .. '.', 'X', 'g')),
          }
        end, [[\%#=]] .. engine)
      )
    end
  end)

  for _, engine in ipairs({ 1, 2 }) do
    it('replaces only the requested joined characters in engine ' .. engine, function()
      local p = [[\%#=]] .. engine
      local woman, girl, boy, join = '👩', '👧', '👦', n.fn.nr2char(0x200d)
      local short = woman .. join .. girl
      local family, other = short .. join .. boy, woman .. join .. boy .. join .. girl
      local file = n.fn.tempname()
      t.finally(function()
        os.remove(file)
      end)
      n.command('edit ' .. n.fn.fnameescape(file))
      local function replace(atom, expected)
        n.api.nvim_buf_set_lines(0, 0, -1, false, { family, other, short, 'x', family .. family })
        n.command('silent %s/' .. p .. atom .. '/YES/ge')
        n.command('write')
        eq(expected, n.fn.readfile(file))
      end
      replace(family, { 'YES', other, short, 'x', 'YESYES' })
      replace('[' .. family .. 'x]', { 'YES', other, short, 'YES', 'YESYES' })
      replace('[^' .. family .. 'x]', { family, 'YES', 'YES', 'x', family .. family })
      replace('[' .. family .. [[x]\+]], { 'YES', other, short, 'YES', 'YES' })
      replace('[' .. short .. ']', { family, other, 'YES', 'x', family .. family })

      local acute, tilde = n.fn.nr2char(0x301), n.fn.nr2char(0x303)
      local function joined(before, after)
        return woman .. before .. join .. girl .. after
      end
      local pat = p .. '[' .. joined(acute .. tilde, '') .. ']'
      local right = joined(tilde .. acute .. acute, '')
      eq({ right, 1, 1 + #right }, n.fn.matchstrpos('!' .. right, pat))
      eq('', n.fn.matchstr(joined(tilde, acute), pat))
      -- Explicit \Z literals compare bases, as in the pinned engines.
      eq(other, n.fn.matchstr(other, p .. [[\Z]] .. family))
    end)
  end

  it('limits a look-behind to its character count in both engines', function()
    for _, engine in ipairs({ 1, 2 }) do
      eq(
        {
          fits = { 'b', 3, 4 },
          too_long = { '', -1, -1 },
          cluster = { 'x', 3, 4 },
          negative = { '', -1, -1 },
          buf_fits = { 1, 4 },
          buf_too_long = { 0, 0 },
          prev_line = { 2, 2 },
          prev_line_too_long = { 0, 0 },
        },
        n.exec_lua(function(p)
          local function matchpos(s, pat)
            return vim.fn.matchstrpos(s, p .. pat)
          end
          local function searchpos(lines, pat)
            vim.api.nvim_buf_set_lines(0, 0, -1, true, lines)
            vim.api.nvim_win_set_cursor(0, { 1, 0 })
            return vim.fn.searchpos(p .. pat, 'cW')
          end
          -- "e" with a combining acute accent is one character.
          local e_acute = 'e\204\129'
          return {
            fits = matchpos('aéb', [[\(aé\)\@2<=b]]),
            too_long = matchpos('xaéb', [[\(xaé\)\@2<=b]]),
            cluster = matchpos(e_acute .. 'x', [[\(]] .. e_acute .. [[\)\@1<=x]]),
            negative = matchpos('ééb', [[\(éé\)\@2<!b]]),
            buf_fits = searchpos({ 'aéb' }, [[\(aé\)\@2<=b]]),
            buf_too_long = searchpos({ 'xaéb' }, [[\(xaé\)\@2<=b]]),
            -- After crossing a line boundary, the limit counts from the end of the line.
            prev_line = searchpos({ 'éé', 'xb' }, [[\(éé\nx\)\@2<=b]]),
            prev_line_too_long = searchpos({ 'xéé', 'b' }, [[\(xéé\n\)\@2<=b]]),
          }
        end, [[\%#=]] .. engine)
      )
    end
  end)

  it('does not start a literal search inside a joined character', function()
    local join = n.fn.nr2char(0x200d)
    local pair = '👩' .. join .. '👧'
    local family = '👨' .. join .. pair
    local a, b, c = n.fn.nr2char(0x1f1e6), n.fn.nr2char(0x1f1e7), n.fn.nr2char(0x1f1e8)
    local file = n.fn.tempname()
    t.finally(function()
      os.remove(file)
    end)
    n.command('edit ' .. n.fn.fnameescape(file))
    for _, engine in ipairs({ 1, 2 }) do
      local p = [[\%#=]] .. engine
      for _, row in ipairs({ { family, pair }, { family, '👧' }, { a .. b .. c .. a, b .. c } }) do
        local whole, target = unpack(row)
        local line = whole .. ' ' .. target
        for _, suffix in ipairs({ '', [[\+]] }) do
          local pat = p .. target .. suffix
          n.api.nvim_buf_set_lines(0, 0, -1, false, { whole, line })
          n.command('silent %s/' .. pat .. '/YES/ge')
          n.command('write')
          eq({ whole, whole .. ' YES' }, n.fn.readfile(file))
          eq({ target, #whole + 1, #line }, n.fn.matchstrpos(line, pat))
        end
      end
      -- An explicitly supplied byte start can select the suffix as its own search subject.
      eq({ pair, 7, #family }, n.fn.matchstrpos(family, p .. pair, 7))
    end
  end)

  it('does not end a literal search in the middle of a family or flag', function()
    local join = n.fn.nr2char(0x200d)
    local a, b = n.fn.nr2char(0x1f1e6), n.fn.nr2char(0x1f1e7)
    local file = n.fn.tempname()
    t.finally(function()
      os.remove(file)
    end)
    n.command('edit ' .. n.fn.fnameescape(file))
    for _, engine in ipairs({ 1, 2 }) do
      for _, row in ipairs({ { '👩', '👩' .. join .. '👧' }, { a, a .. b } }) do
        local target, whole = unpack(row)
        local pat = [[\%#=]] .. engine .. 'x' .. target
        n.api.nvim_buf_set_lines(0, 0, -1, false, { 'x' .. whole .. ' x' .. target })
        n.command('silent %s/' .. pat .. '/YES/ge')
        n.command('write')
        eq({ 'x' .. whole .. ' YES' }, n.fn.readfile(file))
      end
    end
  end)

  it('keeps the explicit composing atom after a control character', function()
    local mark = n.fn.nr2char(0x301)
    local text = 'x\t' .. mark .. '!'
    for _, engine in ipairs({ 1, 2 }) do
      local p = [[\%#=]] .. engine
      eq('', n.fn.matchstr(text, p .. 'x\t'))
      eq({ '\t' .. mark, 1, 4 }, n.fn.matchstrpos(text, p .. '\t' .. [[\%C]]))
    end
  end)

  it('uses the same literal boundaries in parallel global and vimgrep', function()
    eq(
      { 1, { { 9000, 3 } } },
      n.exec_lua(function()
        local lines = vim.fn['repeat']({ 'filler' }, 9000)
        lines[1] = '👩' .. vim.fn.nr2char(0x200d) .. '👧!'
        lines[9000] = 'x 👧!'
        vim.api.nvim_buf_set_lines(0, 0, -1, false, lines)
        vim.api.nvim_buf_set_name(0, 'Xregexp_literal_boundary')
        vim.g.n = 0
        vim.cmd([[silent g/\%#=2👧!/let g:n += 1]])
        vim.cmd([[silent vimgrep /\%#=2👧!/j %]])
        return {
          vim.g.n,
          vim.tbl_map(function(e)
            return { e.lnum, e.col }
          end, vim.fn.getqflist()),
        }
      end)
    )
  end)

  it('repeats a joined literal without cutting another character in two', function()
    local join, acute, tilde = n.fn.nr2char(0x200d), n.fn.nr2char(0x301), n.fn.nr2char(0x303)
    local short = '👩' .. join .. '👧'
    local long = short .. join .. '👦'
    local file = n.fn.tempname()
    t.finally(function()
      os.remove(file)
    end)
    n.command('edit ' .. n.fn.fnameescape(file))
    for _, engine in ipairs({ 1, 2 }) do
      local p = [[\%#=]] .. engine
      for _, repeat_pat in ipairs({ [[\+]], [[\{1,2}]] }) do
        n.api.nvim_buf_set_lines(0, 0, -1, false, { long, short .. short, short .. long })
        n.command('silent %s/' .. p .. short .. repeat_pat .. '/YES/ge')
        n.command('write')
        eq({ long, 'YES', 'YES' .. long }, n.fn.readfile(file))
      end
      local pat = p .. '👩' .. acute .. join .. '👧'
      local marked = '👩' .. tilde .. acute .. join .. '👧'
      eq(marked, n.fn.matchstr(marked, pat))
      eq('', n.fn.matchstr(short .. acute, pat))
    end
  end)

  it('matches all requested marks on a literal in any order', function()
    local acute, tilde = n.fn.nr2char(0x301), n.fn.nr2char(0x303)
    local marked = 'e' .. tilde .. acute
    for _, engine in ipairs({ 1, 2 }) do
      local p = [[\%#=]] .. engine
      for _, pattern in ipairs({ 'e' .. acute, 'e' .. acute .. tilde }) do
        eq({ marked, 1, 1 + #marked }, n.fn.matchstrpos('!' .. marked, p .. pattern))
        eq(
          '[' .. marked .. marked .. '!]',
          n.fn.substitute(marked .. marked .. '!', p .. pattern .. [[\+!]], '[&]', '')
        )
      end
      eq(
        '[' .. marked .. ']!',
        n.fn.substitute(marked .. '!', p .. [[\(e]] .. acute .. [[\)!]], [[[\1]!]], '')
      )
      eq('', n.fn.matchstr('e' .. acute .. 'x' .. tilde, p .. 'e' .. acute .. tilde))
      eq('', n.fn.matchstr('o' .. tilde .. acute, p .. 'e' .. acute))
      eq('', n.fn.matchstr(marked, p .. 'e'))
    end
  end)

  it('replaces an accented literal without leaving extra marks in the file', function()
    local acute, tilde = n.fn.nr2char(0x301), n.fn.nr2char(0x303)
    local file = n.fn.tempname()
    t.finally(function()
      os.remove(file)
    end)
    n.command('edit ' .. n.fn.fnameescape(file))
    for _, engine in ipairs({ 1, 2 }) do
      local missing = 'menu: cafe' .. tilde .. '!'
      n.api.nvim_buf_set_lines(
        0,
        0,
        -1,
        false,
        { 'header', 'menu: cafe' .. tilde .. acute .. '!', missing }
      )
      n.api.nvim_win_set_cursor(0, { 1, 0 })
      local pat = [[\%#=]] .. engine .. 'cafe' .. acute .. '!'
      eq({ 2, 7 }, n.fn.searchpos(pat, 'W'))
      n.command('%s/' .. pat .. '/tea!/')
      n.command('write')
      eq({ 'header', 'menu: tea!', missing }, n.fn.readfile(file))
    end
  end)

  it('does not finish a look-around or atomic group inside an accented character', function()
    local accented = 'xe' .. n.fn.nr2char(0x301)
    for _, engine in ipairs({ 1, 2 }) do
      local p = [[\%#=]] .. engine
      eq('', n.fn.matchstr(accented, p .. [[xe\@=]]))
      eq('x', n.fn.matchstr(accented, p .. [[xe\@!]]))
      eq('', n.fn.matchstr(accented, p .. [[x\(e\)\@>]]))
      eq('', n.fn.matchstr(accented, p .. [[xe\@=e\%C]]))
      eq(accented, n.fn.matchstr(accented, p .. [[xe\@!e\%C]]))
      eq('x', n.fn.matchstr(accented, p .. [[x\(e\%C\)\@=]]))
      eq('x', n.fn.matchstr('xe', p .. [[xe\@=]]))
    end
  end)

  it('does not replace text based on a partial-character look-ahead', function()
    local accented = 'id=xe' .. n.fn.nr2char(0x301)
    local file = n.fn.tempname()
    t.finally(function()
      os.remove(file)
    end)
    n.command('edit ' .. n.fn.fnameescape(file))
    for _, engine in ipairs({ 1, 2 }) do
      n.api.nvim_buf_set_lines(0, 0, -1, false, { '---', accented, 'id=xe' })
      n.api.nvim_win_set_cursor(0, { 1, 0 })
      local pat = [[\%#=]] .. engine .. [[xe\@=]]
      eq({ 3, 4 }, n.fn.searchpos(pat, 'W'))
      n.command('%s/' .. pat .. '/X/g')
      n.command('write')
      eq({ '---', accented, 'id=Xe' }, n.fn.readfile(file))
    end
  end)

  it('keeps NFA alternatives and new searches on character boundaries', function()
    local acute = n.fn.nr2char(0x301)
    local e = 'e' .. acute
    local p = [[\%#=2]]
    for _, pat in ipairs({ [[e\|.]], [[.\|e]], [[\(e\)\|\(.\)]] }) do
      eq({ e, 0, #e }, n.fn.matchstrpos(e .. 'x', p .. pat))
    end
    eq({ e .. 'x', 0, #e + 1 }, n.fn.matchstrpos(e .. 'x', p .. [[e\|[e]x]]))
    eq('', n.fn.matchstr(e .. 'x', p .. 'e.'))
    eq(e .. 'x', n.fn.matchstr(e .. 'x', p .. [[\Ze.]]))
    eq({ acute, 1, #e }, n.fn.matchstrpos(e, p .. [[e\zs\%C]]))
    eq('[' .. acute .. ']', n.fn.substitute(e .. 'x', p .. [[e\(\%C\)x]], '[\\1]', ''))
    eq('<' .. e .. '>/<>', n.fn.substitute(e, p .. [[\(.\)\|\(e\%C\)]], '<\\1>/<\\2>', ''))
    eq('<' .. e .. '>/<>', n.fn.substitute(e, p .. [[\(e\%C\)\|\(.\)]], '<\\1>/<\\2>', ''))
  end)

  it('leaves accented values intact when substituting a plain letter and dot', function()
    local accented = 'id=e' .. n.fn.nr2char(0x301) .. 'x'
    local file = n.fn.tempname()
    t.finally(function()
      os.remove(file)
    end)
    n.command('edit ' .. n.fn.fnameescape(file))
    for _, engine in ipairs({ 1, 2 }) do
      n.api.nvim_buf_set_lines(0, 0, -1, false, { '---', accented, 'id=ex' })
      n.api.nvim_win_set_cursor(0, { 1, 0 })
      local pat = [[\%#=]] .. engine .. 'e.'
      eq({ 3, 4 }, n.fn.searchpos(pat, 'W'))
      n.command('%s/' .. pat .. '/X/g')
      n.command('write')
      eq({ '---', accented, 'id=X' }, n.fn.readfile(file))
    end
  end)

  it('keeps uncaptured marks when rewriting repeated fields in a file', function()
    local mark = n.fn.nr2char(0x301)
    local marked = 'source:fin|copy:fin' .. mark .. '!'
    local file = n.fn.tempname()
    t.finally(function()
      os.remove(file)
    end)
    n.command('edit ' .. n.fn.fnameescape(file))
    for _, engine in ipairs({ 1, 2 }) do
      n.api.nvim_buf_set_lines(0, 0, -1, true, { 'header', marked, 'source:fin|copy:fin!' })
      local pattern = [[silent %s/\%#=]] .. engine .. [[source:\(fin\)|copy:\1]]
      n.command(pattern .. [[!/changed/e]])
      n.command('write')
      eq({ 'header', marked, 'changed' }, n.fn.readfile(file))

      n.command(pattern .. [[\(\%C\)!/[\2]/e]])
      n.command('write')
      eq({ 'header', '[' .. mark .. ']', 'changed' }, n.fn.readfile(file))
    end
  end)

  it('resumes a backreference at its measured byte endpoint', function()
    local acute, grave = n.fn.nr2char(0x301), n.fn.nr2char(0x300)
    for _, engine in ipairs({ 1, 2 }) do
      local p = [[\%#=]] .. engine .. [[source:\(.\+\)|copy:]]
      for _, captured in ipairs({ 'n', 'fin', 'n' .. acute }) do
        local text = 'source:' .. captured .. '|copy:' .. captured .. grave .. '!'
        eq(text, n.fn.substitute(text, p .. [[\1!]], 'changed', ''))
        eq('[' .. grave .. ']', n.fn.substitute(text, p .. [[\1\(\%C\)!]], '[\\2]', ''))
      end
      local text = 'source:n|copy:n' .. grave .. '!'
      eq(
        '<' .. grave .. '>/<>',
        n.fn.substitute(text, p .. [[\%(\1\(\%C\)\|\(.\)\)!]], [[<\2>/<\3>]], '')
      )
      eq(
        '<n' .. grave .. '>/<>',
        n.fn.substitute(text, p .. [[\%(\(.\)\|\1\(\%C\)\)!]], [[<\2>/<\3>]], '')
      )
    end
  end)

  it('matches a decomposed character as one character in both engines', function()
    -- "é" written as "e" and a combining acute accent; a combining tilde.
    local e, tilde = 'e\204\129', '\204\131'
    local acute = e:sub(2)
    for _, engine in ipairs({ 1, 2 }) do
      eq(
        {
          -- A collection matches the whole character.
          collection = '[' .. e .. ']x',
          negated_collection = '[' .. e .. ']x',
          collection_ic = '[' .. e .. ']x',
          class_collection = '[' .. e .. '][x]',
          collection_then_x = '[' .. e .. 'x]',
          collection_extra_accent = '[' .. e .. tilde .. ']x',
          -- A match does not end before an accent.
          repeat_before_accent = '[]' .. e .. '[]x[]',
          plus_before_accent = e .. 'x',
          repeat_after_x = '[x]' .. e,
          repeat_ic = '[x]' .. e,
          precomposed_repeat = '[x]é' .. tilde,
          precomposed_optional = '[x]é' .. tilde,
          repeat_then_skip_accents = '[e' .. e .. '][]x[]',
          -- A lone accent matches a character that has it, and matching goes on.
          lone_accent = e .. 'x',
          lone_accent_then_no_x = '',
          lone_accent_groups = { e .. 'x', e, 'x' },
          lone_accents_any_order = 'x' .. acute .. tilde,
          dot_accent = e .. 'x',
          lone_accent_repeat = '[' .. e .. e .. ']x',
          lone_accent_star = '[' .. e .. '][]x[]',
          -- A repeated class decides by the base character.
          word_repeat = '[' .. e .. e .. 'x]',
          not_word_repeat = e .. e .. '[ ]',
          -- With "\Z" the text the pattern needs may lack the accent.
          needed_text_icombine = '[xe]',
          -- A multi after a decomposed character applies to the whole character.
          decomposed_plus = '[' .. e .. e .. ']x',
          decomposed_star = '[' .. e .. '][]x[]',
          decomposed_count = '[' .. e .. e .. ']' .. e,
          decomposed_optional = '[' .. e .. 'x]',
          two_accents_plus = '[' .. e .. tilde .. e .. tilde .. ']x',
          literal_then_decomposed_star = '[x' .. e .. e .. ']y',
          accent_after_optional_sequence = 'e' .. tilde,
        },
        n.exec_lua(function(p, e_, tilde_)
          local acute_ = e_:sub(2)
          local function sub(s, pat)
            return vim.fn.substitute(s, p .. pat, '[&]', 'g')
          end
          local function str(s, pat)
            return vim.fn.matchstr(s, p .. pat)
          end
          local groups = vim.fn.matchlist(e_ .. 'x', p .. '\\(' .. acute_ .. '\\)\\(x\\)')
          return {
            collection = sub(e_ .. 'x', '[e]'),
            negated_collection = sub(e_ .. 'x', '[^x]'),
            collection_ic = sub(e_ .. 'x', '\\c[E]'),
            class_collection = sub(e_ .. 'x', '[[:alpha:]]'),
            collection_then_x = sub(e_ .. 'x', '[^y]x'),
            collection_extra_accent = sub(e_ .. tilde_ .. 'x', '[' .. e_ .. ']'),
            repeat_before_accent = sub(e_ .. 'x', 'e*'),
            plus_before_accent = sub(e_ .. 'x', 'e\\+'),
            repeat_after_x = sub('x' .. e_, 'xe*'),
            repeat_ic = sub('x' .. e_, '\\cxE*'),
            precomposed_repeat = sub('xé' .. tilde_, 'xé*'),
            precomposed_optional = sub('xé' .. tilde_, 'xé\\='),
            repeat_then_skip_accents = sub('e' .. e_ .. 'x', 'e*\\%C'),
            lone_accent = str(e_ .. 'xy', acute_ .. 'x'),
            lone_accent_then_no_x = str(e_ .. 'y', acute_ .. 'x'),
            lone_accent_groups = vim.list_slice(groups, 1, 3),
            lone_accents_any_order = str(
              'e' .. tilde_ .. ' x' .. acute_ .. tilde_,
              tilde_ .. acute_
            ),
            dot_accent = str('a' .. e_ .. 'x', '.' .. acute_ .. 'x'),
            lone_accent_repeat = sub(e_ .. e_ .. 'x', acute_ .. '\\+'),
            lone_accent_star = sub(e_ .. 'x', acute_ .. '*'),
            word_repeat = sub(e_ .. e_ .. 'x', '\\w\\+'),
            not_word_repeat = sub(e_ .. e_ .. ' ', '\\W\\+'),
            needed_text_icombine = sub('xe', '.*' .. e_ .. '\\Z'),
            decomposed_plus = sub(e_ .. e_ .. 'x', e_ .. '\\+'),
            decomposed_star = sub(e_ .. 'x', e_ .. '*'),
            decomposed_count = sub(e_ .. e_ .. e_, e_ .. '\\{2}'),
            decomposed_optional = sub(e_ .. 'x', e_ .. '\\=x'),
            two_accents_plus = sub(e_ .. tilde_ .. e_ .. tilde_ .. 'x', e_ .. tilde_ .. '\\+'),
            literal_then_decomposed_star = sub('x' .. e_ .. e_ .. 'y', 'x' .. e_ .. '*'),
            accent_after_optional_sequence = str('xe' .. tilde_, '\\%[ab]' .. tilde_),
          }
        end, [[\%#=]] .. engine, e, tilde)
      )
    end
  end)

  it('folds the base of an accented NFA literal and collection', function()
    local acute, grave = n.fn.nr2char(0x301), n.fn.nr2char(0x300)
    local text = 'e' .. acute
    for _, atom in ipairs({ 'E' .. acute, '[E' .. acute .. ']' }) do
      eq(text, n.fn.matchstr(text, [[\%#=2\c]] .. atom))
      eq('', n.fn.matchstr(text, [[\%#=2\C]] .. atom))
      eq('', n.fn.matchstr('e' .. grave, [[\%#=2\c]] .. atom))
      eq(text .. grave, n.fn.matchstr(text .. grave, [[\%#=2\c]] .. atom))
    end
    eq('e' .. grave, n.fn.matchstr('e' .. grave, [[\%#=2\c\ZE]] .. acute))
    local word = n.fn.nr2char(0x212a) .. acute .. 'x' -- Kelvin sign folds to one-byte "k".
    eq({ word, 1, 1 + #word }, n.fn.matchstrpos('!' .. word, [[\%#=2\ck]] .. acute .. 'x'))
  end)

  it('finds and replaces both cases of an accented letter with ignorecase', function()
    local acute = n.fn.nr2char(0x301)
    local grave = n.fn.nr2char(0x300)
    local lines = { 'menu', 'cafe' .. acute, 'CAFE' .. acute, 'cafe' .. grave, 'cafe' }
    n.api.nvim_buf_set_lines(0, 0, -1, true, lines)
    n.command('set ignorecase nosmartcase')
    local pattern = [[\%#=2E]] .. acute
    eq({ 2, 4 }, n.fn.searchpos(pattern, 'W'))
    n.command('silent %s/' .. pattern .. '/X/g')
    eq(
      { 'menu', 'cafX', 'CAFX', 'cafe' .. grave, 'cafe' },
      n.api.nvim_buf_get_lines(0, 0, -1, true)
    )
  end)

  it('consumes complete characters when ignoring composing marks', function()
    local acute, grave = n.fn.nr2char(0x301), n.fn.nr2char(0x300)
    local e = 'e' .. acute
    local kelvin = n.fn.nr2char(0x212a) .. grave
    for _, engine in ipairs({ 1, 2 }) do
      local p = [[\%#=]] .. engine .. [[\Z]]
      for _, case in ipairs({
        { '!' .. e .. grave, 'e' },
        { '!' .. e .. e, [[e\+]] },
        { '!' .. e .. e, 'e*' },
        { '!' .. e .. e .. 'x', [[e\+x]] },
        { '!' .. kelvin, [[\ck]] },
        { '!' .. e .. '-e' .. grave, [[\(e\)-\1]] },
        { '!e-e' .. grave, [[\(e\)-\1]] },
      }) do
        -- Start the search after the sentinel (e* could also match zero bytes there).
        eq({ case[1]:sub(2), 1, #case[1] }, n.fn.matchstrpos(case[1], p .. case[2], 1))
      end
      eq('', n.fn.matchstr('x' .. acute, p .. 'e'))
      eq('', n.fn.matchstr('e' .. grave, p .. acute))
      eq(e, n.fn.matchstr(e, p .. acute))
    end
  end)

  it('does not leave composing marks on a replacement with \\Z', function()
    local acute = n.fn.nr2char(0x301)
    local file = n.fn.tempname()
    t.finally(function()
      os.remove(file)
    end)
    n.command('edit ' .. n.fn.fnameescape(file))
    n.api.nvim_buf_set_lines(0, 0, -1, true, { 'item=cafe' .. acute, 'item=cafe', 'other=tea' })
    n.command([[silent %s/\%#=1\Zcafe/tea/g]])
    n.command('write')
    eq({ 'item=tea', 'item=tea', 'other=tea' }, n.fn.readfile(file))
  end)

  it('consumes marks at the end of a multiline backreference with \\Z', function()
    local acute = n.fn.nr2char(0x301)
    for _, engine in ipairs({ 1, 2 }) do
      n.api.nvim_buf_set_lines(0, 0, -1, true, {
        'source:cafe',
        'e|copy:cafe',
        'e' .. acute .. '!',
        'end',
      })
      n.command([[silent %s/\%#=]] .. engine .. [[\Zsource:\(.\+\n.\+\)|copy:\1!/equal/e]])
      eq({ 'equal', 'end' }, n.api.nvim_buf_get_lines(0, 0, -1, true))
    end
  end)

  for _, engine in ipairs({ 1, 2 }) do
    it('matches accented collection alternatives independently in engine ' .. engine, function()
      local acute, grave = n.fn.nr2char(0x301), n.fn.nr2char(0x300)
      local e, other = 'e' .. acute, 'e' .. grave
      local p = [[\%#=]] .. engine
      local function sub(text, pat)
        return n.fn.substitute(text, p .. pat, '[&]', 'g')
      end
      for _, pat in ipairs({ '[' .. e .. 'x]', '[x' .. e .. ']' }) do
        eq('[x][' .. e .. ']e' .. other, sub('x' .. e .. 'e' .. other, pat))
        eq('e[' .. e .. 'x]e', sub('e' .. e .. 'xe', pat .. [[\+]]))
      end
      local folded = 'E' .. acute
      eq('[X][' .. folded .. ']E', sub('X' .. folded .. 'E', [[\c[]] .. e .. 'x]'))
      eq('X' .. folded .. '[E]', sub('X' .. folded .. 'E', [[\c[^x]] .. e .. ']'))
      eq('[x]' .. e .. '[e]', sub('x' .. e .. 'e', '[^' .. e .. ']'))
      eq('[ex]' .. e .. '[y]', sub('ex' .. e .. 'y', '[^' .. e .. [[]\+]]))
      for _, alt in ipairs({ '0-9', '[:digit:]', '!-?', '!-@' }) do
        eq('[2][' .. e .. ']e', sub('2' .. e .. 'e', '[' .. e .. alt .. ']'))
      end
      eq('[e][' .. e .. ']', sub('e' .. e, '[' .. e .. 'e]'))
      eq(
        '[' .. other .. '] [' .. e .. '] e',
        sub(other .. ' ' .. e .. ' e', '[' .. other .. e .. ']')
      )
      n.api.nvim_buf_set_lines(0, 0, -1, true, { 'index', 'caf' .. e, 'cafe', 'boxes' })
      local pat = p .. '[' .. e .. 'x]'
      eq({ 1, 5 }, n.fn.searchpos(pat, 'W'))
      n.command('silent %s/' .. pat .. '/X/g')
      eq({ 'indeX', 'cafX', 'cafe', 'boXes' }, n.api.nvim_buf_get_lines(0, 0, -1, true))
    end)
  end

  it('requires each captured newline when replacing a multiline backreference', function()
    local file = n.fn.tempname()
    t.finally(function()
      os.remove(file)
    end)
    n.command('edit ' .. n.fn.fnameescape(file))
    local kelvin = n.fn.nr2char(0x212a)
    local acute = n.fn.nr2char(0x301)
    for _, engine in ipairs({ 1, 2 }) do
      local function replay(pattern, lines, result)
        n.api.nvim_buf_set_lines(0, 0, -1, true, lines)
        n.command([[silent %s/\%#=]] .. engine .. pattern .. '/same/e')
        n.command('write')
        eq(result or lines, n.fn.readfile(file))
      end
      local pattern = [[source:\(.*\n.*\)|copy:\1!]]
      replay(pattern, { 'source:cafe', 'fin|copy:cafeteria', 'fin!tail' })
      replay(pattern, { 'source:cafe', 'fin|copy:cafe', 'fin!tail' }, { 'sametail' })
      replay(pattern, { 'source:', 'fin|copy:', 'fin!tail' }, { 'sametail' })
      replay(pattern, { 'source:', 'fin|copy:extra', 'fin!tail' })
      replay([[\c]] .. pattern, { 'source:k', 'fin|copy:' .. kelvin, 'FIN!tail' }, { 'sametail' })
      replay(
        [[\c\Z]] .. pattern,
        { 'source:k', 'fin|copy:' .. kelvin .. acute, 'FIN!tail' },
        { 'sametail' }
      )
      local three = [[source:\(.*\n\n.*\)|copy:\1!]]
      replay(three, { 'source:x', '', 'z|copy:x', 'extra', 'z!' })
      replay(three, { 'source:x', '', 'z|copy:x', '', 'z!' }, { 'same' })
    end
  end)

  it('preserves other paths while testing a multiline backreference', function()
    for _, engine in ipairs({ 1, 2 }) do
      n.api.nvim_buf_set_lines(0, 0, -1, true, { 'source:cafe', 'fin|copy:cafe', 'other?' })
      n.command(
        [[silent %s/\%#=]] .. engine .. [[source:\(.*\n.*\)|copy:\%(\1!\|cafe\nother?\)/ok/e]]
      )
      eq({ 'ok' }, n.api.nvim_buf_get_lines(0, 0, -1, true))
    end
  end)

  it('resumes a multiline replay before uncaptured composing marks', function()
    local acute = n.fn.nr2char(0x301)
    for _, engine in ipairs({ 1, 2 }) do
      local lines = { 'source:cafe', 'e|copy:cafe', 'e' .. acute .. '!' }
      n.api.nvim_buf_set_lines(0, 0, -1, true, lines)
      local p = [[silent %s/\%#=]] .. engine .. [[source:\(.*\n.*\)|copy:\1]]
      n.command(p .. [[!/changed/e]])
      eq(lines, n.api.nvim_buf_get_lines(0, 0, -1, true))
      n.command(p .. [[\(\%C\)!/[\2]/e]])
      eq({ '[' .. acute .. ']' }, n.api.nvim_buf_get_lines(0, 0, -1, true))
    end
  end)

  it('matches case-folded letters in and after repeats in both engines', function()
    local kelvin = '\226\132\170' -- KELVIN SIGN, which folds to "k"
    for _, engine in ipairs({ 1, 2 }) do
      eq(
        {
          repeat_long_s = 'x[ſſ]x',
          repeat_s = 'x[ss]x',
          repeat_kelvin = 'x[' .. kelvin .. kelvin .. ']x',
          -- The letter after a repeat.
          after_repeat_long_s = '[aſ]',
          after_repeat_s = '[as]',
          after_repeat_omega = '[xω]',
        },
        n.exec_lua(function(p, kelvin_)
          local function sub(s, pat)
            return vim.fn.substitute(s, p .. pat, '[&]', 'g')
          end
          return {
            repeat_long_s = sub('xſſx', '\\cs\\+'),
            repeat_s = sub('xssx', '\\cſ\\+'),
            repeat_kelvin = sub('x' .. kelvin_ .. kelvin_ .. 'x', '\\ck\\+'),
            after_repeat_long_s = sub('aſ', '\\ca*s'),
            after_repeat_s = sub('as', '\\ca*ſ'),
            after_repeat_omega = sub('xω', '\\cx*Ω'),
          }
        end, [[\%#=]] .. engine, kelvin)
      )
    end
  end)

  it('counts the passes of a repeated group after backing up in both engines', function()
    for _, engine in ipairs({ 1, 2 }) do
      eq(
        -- "ab" and then "x" is one pass, and "\{2}" needs two.
        { last_pass_backed_up = {} },
        n.exec_lua(function(p)
          return {
            last_pass_backed_up = vim.fn.matchlist('abx', p .. [[\(a\|ab\|bx\)\{2}x]]),
          }
        end, [[\%#=]] .. engine)
      )
    end
  end)

  it('repeats a group that matches nothing as often as \\{n,m} needs in both engines', function()
    for _, engine in ipairs({ 1, 2 }) do
      eq(
        {
          empty_text = { '', '' },
          after_a_letter = { 'ab', '' },
          lazy = { 'x', '' },
          -- Needs the inner loop's count restored, or the outer loop repeats until E363.
          nested = {},
        },
        n.exec_lua(function(p)
          local function ml(str, pat)
            return vim.list_slice(vim.fn.matchlist(str, p .. pat), 1, 2)
          end
          return {
            empty_text = ml('', [[\(a\|\)\{2}]]),
            after_a_letter = ml('ab', [[\(a\|\)\{3}b]]),
            lazy = ml('x', [[\(a\|\)\{-2,}x]]),
            nested = ml('', [[\%(\%(a\|\)\{-}\)\+x]]),
          }
        end, [[\%#=]] .. engine)
      )
    end
  end)

  it('substitutes every complete flag in a run of adjacent flags', function()
    local flag = n.fn.nr2char(0x1f1e6) .. n.fn.nr2char(0x1f1e7)
    local file = n.fn.tempname()
    t.finally(function()
      os.remove(file)
    end)
    n.command('edit ' .. n.fn.fnameescape(file))
    for _, engine in ipairs({ 1, 2 }) do
      n.api.nvim_buf_set_lines(0, 0, -1, false, { flag:rep(3), flag .. ' ' .. flag })
      n.command('silent %s/' .. [[\%#=]] .. engine .. flag .. '/X/g')
      n.command('write')
      eq({ 'XXX', 'X X' }, n.fn.readfile(file))
    end
  end)

  it('keeps a multibyte character after a backslash in a substitute string', function()
    eq(
      { str = 'é-É-é\204\129', buf = { 'é-É-é\204\129' } },
      n.exec_lua(function()
        -- Each \é gave "Ã", from the first byte of "é".
        local sub = '\\é-\\U\\é\\E-\\é\204\129'
        local r = { str = vim.fn.substitute('x', 'x', sub, '') }
        vim.api.nvim_buf_set_lines(0, 0, -1, false, { 'x' })
        vim.cmd('silent s/x/' .. sub .. '/')
        r.buf = vim.api.nvim_buf_get_lines(0, 0, -1, false)
        return r
      end)
    )
  end)

  it('matches with the DFA of an NFA program what the NFA engine matches', function()
    for _, engine in ipairs({ 1, 2 }) do
      eq(
        {
          loop_exit = { 'x', 40, 41 },
          isk_before = { 0, 1 },
          isk_after = { 0, 3 },
          ic_off = { 'abc', 5, 8 },
          ic_on = { 'Abc', 5, 8 },
          byte_read = { 4, 5 },
          byte_before = { 7, 8 },
          byte_after = { 0, 1 },
        },
        n.exec_lua(function(p)
          -- A program gets its DFA after some matches in a release build, at once in a debug
          -- build, which also checks each of its matches against the NFA engine.
          local function each(f)
            local first = f()
            for _ = 1, 15 do
              assert(vim.deep_equal(f(), first), 'a repeated match changed')
            end
            return first
          end
          local fn = vim.fn
          local r = {}
          -- The empty pass of the loop reaches the end of the pattern before "y" is read.
          r.loop_exit = each(function()
            return fn.matchstrpos(('-'):rep(40) .. 'xy', p .. [[x\%(y\{-}\)\+]])
          end)
          local keyword = vim.regex(p .. [[\<\k\+\>]])
          r.isk_before = each(function()
            return { keyword:match_str('a-b c') }
          end)
          vim.bo.iskeyword = vim.bo.iskeyword .. ',-'
          r.isk_after = each(function()
            return { keyword:match_str('a-b c') }
          end)
          r.ic_off = each(function()
            return fn.matchstrpos('xAbc abc', p .. [[\<abc\>]])
          end)
          vim.o.ignorecase = true
          r.ic_on = each(function()
            return fn.matchstrpos('xAbc Abc', p .. [[\<abc\>]])
          end)
          -- "é" is a word character: read while matching, before the match and after it.
          local eow = vim.regex(p .. [[b\>]])
          r.byte_read = each(function()
            return { eow:match_str('bé b') }
          end)
          local word = vim.regex(p .. [[\<b\w*]])
          r.byte_before = each(function()
            return { word:match_str('éb xb bé') }
          end)
          r.byte_after = each(function()
            return { word:match_str('b é') }
          end)
          return r
        end, [[\%#=]] .. engine)
      )
      n.clear()
    end
  end)

  it('leaves a match the automatic engine gives up on to the NFA engine', function()
    for _, text in ipairs({ ('ab'):rep(50001), ('axay'):rep(50001) .. 'a' }) do
      eq(
        [[Switching to backtracking RE engine for pattern: \<x\|y\>]],
        n.exec_lua(function(input)
          vim.g.text = input
          vim.o.verbose = 1
          return vim.trim(vim.fn.execute([[echo matchstr(g:text, '\<x\|y\>')]]))
        end, text)
      )
    end
  end)

  it('preserves automatic fallback and compiled-program reuse with alternative starters', function()
    for _, pattern in ipairs({ [[\({\)\|\(}\)]], [[{\|}]] }) do
      eq(
        {
          short = { 10, 12 },
          long = {},
          forced = { 100005, 100007 },
          before_fallback = { 10, 12 },
          fallback = { 100005, 100006 },
          after_fallback = {},
        },
        n.exec_lua(function(pat)
          local short = ('-'):rep(10) .. '\193\187'
          local long = ('-'):rep(100005)
          local reused = vim.regex([[\%#=0]] .. pat)
          for _ = 1, 128 do
            reused:match_str(('-'):rep(40) .. '{}')
          end
          local result = {
            short = { vim.regex([[\%#=0]] .. pat):match_str(short) },
            long = { vim.regex([[\%#=0]] .. pat):match_str(long .. '\193\187') },
            forced = { vim.regex([[\%#=2]] .. pat):match_str(long .. '\193\187') },
            before_fallback = { reused:match_str(short) },
          }
          result.fallback = { reused:match_str(long .. '{') }
          result.after_fallback = { reused:match_str(short) }
          return result
        end, pattern)
      )
    end
  end)

  it('reads a "-" after a class in a collection in both engines', function()
    for _, engine in ipairs({ 1, 2 }) do
      eq(
        {
          classes = { 'x', '-', 'A', '' },
          substitute = { 'XXX0' },
          -- A range cannot end with a class: this is "a" to "[".
          class_range_end = 'E944',
        },
        n.exec_lua(function(p)
          local pat = p .. '[[:lower:]-[:upper:]]'
          local r = { classes = {} }
          for _, s in ipairs({ 'x', '-', 'A', '0' }) do
            table.insert(r.classes, vim.fn.matchstr(s, pat))
          end
          vim.api.nvim_buf_set_lines(0, 0, -1, false, { 'a-B0' })
          vim.cmd('silent s/' .. pat .. '/X/g')
          r.substitute = vim.api.nvim_buf_get_lines(0, 0, -1, false)
          local ok, err = pcall(vim.fn.matchstr, 'x', p .. '[a-[:upper:]]')
          r.class_range_end = not ok and err:match('E%d+') or 'no error'
          return r
        end, [[\%#=]] .. engine)
      )
    end
  end)

  it('matches a line break with a collection at the end of a line in both engines', function()
    for _, engine in ipairs({ 1, 2 }) do
      eq(
        {
          -- The line break right after "a" is a match of its own.
          count = '5 matches on 3 lines',
          newline_item = { 'XcXaX' },
        },
        n.exec_lua(function(p)
          local api = vim.api
          api.nvim_buf_set_lines(0, 0, -1, false, { 'a', '', 'b1' })
          local r = {}
          r.count = api.nvim_exec2('%s/' .. p .. [[\_[a-z]//gn]], { output = true }).output
          api.nvim_buf_set_lines(0, 0, -1, false, { 'ca' })
          vim.cmd('silent s/' .. p .. [=[[\n]\|y*/X/g]=])
          r.newline_item = api.nvim_buf_get_lines(0, 0, -1, false)
          return r
        end, [[\%#=]] .. engine)
      )
    end
  end)

  it('matches a line break with a \\& branch in both engines', function()
    for _, engine in ipairs({ 1, 2 }) do
      eq(
        {
          -- The match starts at the end of the first line.
          search = { 1, 2 },
          substitute = { '[ ][b][x][', ']' },
        },
        n.exec_lua(function(p)
          local api = vim.api
          api.nvim_buf_set_lines(0, 0, -1, false, { 'x', 'foo' })
          api.nvim_win_set_cursor(0, { 1, 0 })
          local r = {}
          r.search = vim.fn.searchpos(p .. [[x*\&\_s*foo]], 'cnW')
          api.nvim_buf_set_lines(0, 0, -1, false, { ' bx' })
          vim.cmd('silent s/' .. p .. [[x\{-}\&\_./[&]/g]])
          r.substitute = api.nvim_buf_get_lines(0, 0, -1, false)
          return r
        end, [[\%#=]] .. engine)
      )
    end
  end)
end)
