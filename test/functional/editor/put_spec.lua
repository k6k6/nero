local t = require('test.testutil')
local n = require('test.functional.testnvim')()
local Screen = require('test.functional.ui.screen')

local describe, it, before_each = t.describe, t.it, t.before_each
local clear = n.clear
local insert = n.insert
local feed = n.feed
local expect = n.expect
local eq = t.eq
local map = vim.tbl_map
local filter = vim.tbl_filter
local command = n.command
local curbuf_contents = n.curbuf_contents
local fn = n.fn
local api = n.api
local eval = n.eval
local exec = n.exec
local exec_capture = n.exec_capture
local exec_lua = n.exec_lua
local dedent = t.dedent

local function reset()
  command('bwipe! | new')
  insert([[
  Line of words 1
  Line of words 2]])
  command('goto 1')
  feed('itest_string.<esc>u')
  fn.setreg('a', 'test_stringa', 'V')
  fn.setreg('b', 'test_stringb\ntest_stringb\ntest_stringb', 'b')
  fn.setreg('"', 'test_string"', 'v')
end

-- We check the last inserted register ". in each of these tests because it is
-- implemented completely differently in do_put().
-- It is implemented differently so that control characters and imap'ped
-- characters work in the same manner when pasted as when inserted.
describe('put command', function()
  clear()
  before_each(reset)

  local function visual_marks_zero()
    for _, v in pairs(fn.getpos("'<")) do
      if v ~= 0 then
        return false
      end
    end
    for _, v in pairs(fn.getpos("'>")) do
      if v ~= 0 then
        return false
      end
    end
    return true
  end

  -- {{{ Where test definitions are run
  local function run_test_variations(test_variations, extra_setup)
    reset()
    if extra_setup then
      extra_setup()
    end
    local init_contents = curbuf_contents()
    local init_cursorpos = fn.getcurpos()
    local assert_no_change = function()
      expect(init_contents)
      eq(init_cursorpos, fn.getcurpos())
    end

    for _, test in pairs(test_variations) do
      it(test.description, function()
        if extra_setup then
          extra_setup()
        end
        local orig_dotstr = fn.getreg('.')
        t.ok(visual_marks_zero())
        -- Make sure every test starts from the same conditions
        assert_no_change()
        local was_cli = test.test_action()
        test.test_assertions(test.exception_table, false)
        -- Undo puts the cursor and text back to before the change.
        feed('u')
        assert_no_change()

        -- Should not have changed the ". register
        -- If we paste the ". register with a count we can't avoid
        -- changing this register, hence avoid this check.
        if not test.exception_table.dot_reg_changed then
          eq(orig_dotstr, fn.getreg('.'))
        end

        -- Doing something, undoing it, and then redoing it should
        -- leave us in the same state as just doing it once.
        -- For :ex actions we want '@:', for normal actions we want '.'

        -- The '.' redo doesn't work for visual put so just exit if
        -- it was tested.
        -- We check that visual put was used by checking if the '< and
        -- '> marks were changed.
        if not visual_marks_zero() then
          return
        end

        if was_cli then
          feed('@:')
        else
          feed('.')
        end

        test.test_assertions(test.exception_table, true)
      end)
    end
  end -- run_test_variations()
  -- }}}

  local function create_test_defs(
    test_defs,
    command_base,
    command_creator, -- {{{
    expect_base,
    expect_creator
  )
    local rettab = {}
    local exceptions
    for _, v in pairs(test_defs) do
      if v[4] then
        exceptions = v[4]
      else
        exceptions = {}
      end
      table.insert(rettab, {
        test_action = command_creator(command_base, v[1]),
        test_assertions = expect_creator(expect_base, v[2]),
        description = v[3],
        exception_table = exceptions,
      })
    end
    return rettab
  end -- create_test_defs() }}}

  local function find_cursor_position(expect_string) -- {{{
    -- There must only be one occurrence of the character 'x' in
    -- expect_string.
    -- This function removes that occurrence, and returns the position that
    -- it was in.
    -- This returns the cursor position that would leave the 'x' in that
    -- place if we feed 'ix<esc>' and the string existed before it.
    for linenum, line in pairs(fn.split(expect_string, '\n', 1)) do
      local column = line:find('x')
      if column then
        return { linenum, column }, expect_string:gsub('x', '')
      end
    end
  end -- find_cursor_position() }}}

  -- Action function creators {{{
  local function create_p_action(test_map, substitution)
    local temp_val = test_map:gsub('p', substitution)
    return function()
      feed(temp_val)
      return false
    end
  end

  local function create_put_action(command_base, substitution)
    local temp_val = command_base:gsub('put', substitution)
    return function()
      feed(':' .. temp_val .. '<CR>')
      return true
    end
  end
  -- }}}

  -- Expect function creator {{{
  local function expect_creator(conversion_function, expect_base, conversion_table)
    local temp_expect_string = conversion_function(expect_base, conversion_table)
    local cursor_position, expect_string = find_cursor_position(temp_expect_string)
    return function(exception_table, after_redo)
      expect(expect_string)

      -- Have to use getcurpos() instead of api.nvim_win_get_cursor(0) in
      -- order to account for virtualedit.
      -- We always want the curswant element in getcurpos(), which is
      -- sometimes different to the column element in
      -- api.nvim_win_get_cursor(0).
      -- NOTE: The ".gp command leaves the cursor after the pasted text
      -- when running, but does not when the command is redone with the
      -- '.' command.
      if not (exception_table.redo_position and after_redo) then
        local actual_position = fn.getcurpos()
        eq(cursor_position, { actual_position[2], actual_position[5] })
      end
    end
  end -- expect_creator() }}}

  -- Test definitions {{{
  local function copy_def(def)
    local rettab = { '', {}, '', nil }
    rettab[1] = def[1]
    for k, v in pairs(def[2]) do
      rettab[2][k] = v
    end
    rettab[3] = def[3]
    if def[4] then
      rettab[4] = {}
      for k, v in pairs(def[4]) do
        rettab[4][k] = v
      end
    end
    return rettab
  end

  local normal_command_defs = {
    {
      'p',
      { cursor_after = false, put_backwards = false, dot_register = false },
      'pastes after cursor with p',
    },
    {
      'gp',
      { cursor_after = true, put_backwards = false, dot_register = false },
      'leaves cursor after text with gp',
    },
    {
      '".p',
      { cursor_after = false, put_backwards = false, dot_register = true },
      'works with the ". register',
    },
    {
      '".gp',
      { cursor_after = true, put_backwards = false, dot_register = true },
      'gp works with the ". register',
      { redo_position = true },
    },
    {
      'P',
      { cursor_after = false, put_backwards = true, dot_register = false },
      'pastes before cursor with P',
    },
    {
      'gP',
      { cursor_after = true, put_backwards = true, dot_register = false },
      'gP pastes before cursor and leaves cursor after text',
    },
    {
      '".P',
      { cursor_after = false, put_backwards = true, dot_register = true },
      'P works with ". register',
    },
    {
      '".gP',
      { cursor_after = true, put_backwards = true, dot_register = true },
      'gP works with ". register',
      { redo_position = true },
    },
  }

  -- Add a definition applying a count for each definition above.
  -- Could do this for each transformation (p -> P, p -> gp etc), but I think
  -- it's neater this way (balance between being explicit and too verbose).
  for i = 1, #normal_command_defs do
    local cur = normal_command_defs[i]

    -- Make modified copy of current definition that includes a count.
    local newdef = copy_def(cur)
    newdef[2].count = 2
    cur[2].count = 1
    newdef[1] = '2' .. newdef[1]
    newdef[3] = 'double ' .. newdef[3]

    if cur[2].dot_register then
      if not cur[4] then
        newdef[4] = {}
      end
      newdef[4].dot_reg_changed = true
    end

    normal_command_defs[#normal_command_defs + 1] = newdef
  end

  local ex_command_defs = {
    {
      'put',
      { put_backwards = false, dot_register = false },
      'pastes linewise forwards with :put',
    },
    {
      'put!',
      { put_backwards = true, dot_register = false },
      'pastes linewise backwards with :put!',
    },
    {
      'put .',
      { put_backwards = false, dot_register = true },
      'pastes linewise with the dot register',
    },
    {
      'put! .',
      { put_backwards = true, dot_register = true },
      'pastes linewise backwards with the dot register',
    },
  }

  local function non_dotdefs(def_table)
    return filter(function(d)
      return not d[2].dot_register
    end, def_table)
  end

  -- }}}

  -- Conversion functions {{{
  local function convert_charwise(expect_base, conversion_table, virtualedit_end, visual_put)
    expect_base = dedent(expect_base)
    -- There is no difference between 'P' and 'p' when VIsual_active
    if not visual_put then
      if conversion_table.put_backwards then
        -- Special case for virtualedit at the end of a line.
        local replace_string
        if not virtualedit_end then
          replace_string = 'test_stringx"%1'
        else
          replace_string = 'test_stringx"'
        end
        expect_base = expect_base:gsub('(.)test_stringx"', replace_string)
      end
    end
    if conversion_table.count > 1 then
      local rep_string = 'test_string"'
      local extra_puts = rep_string:rep(conversion_table.count - 1)
      expect_base = expect_base:gsub('test_stringx"', extra_puts .. 'test_stringx"')
    end
    if conversion_table.cursor_after then
      expect_base = expect_base:gsub('test_stringx"', 'test_string"x')
    end
    if conversion_table.dot_register then
      expect_base = expect_base:gsub('(test_stringx?)"', '%1.')
    end
    return expect_base
  end -- convert_charwise()

  local function make_back(string)
    local prev_line
    local rettab = {}
    local string_found = false
    for _, line in pairs(fn.split(string, '\n', 1)) do
      if line:find('test_string') then
        string_found = true
        table.insert(rettab, line)
      else
        if string_found then
          if prev_line then
            table.insert(rettab, prev_line)
            prev_line = nil
          end
          table.insert(rettab, line)
        else
          table.insert(rettab, prev_line)
          prev_line = line
        end
      end
    end
    -- In case there are no lines after the text that was put.
    if prev_line and string_found then
      table.insert(rettab, prev_line)
    end
    return table.concat(rettab, '\n')
  end -- make_back()

  local function convert_linewise(expect_base, conversion_table, _, use_a, indent)
    expect_base = dedent(expect_base)
    if conversion_table.put_backwards then
      expect_base = make_back(expect_base)
    end
    local p_str = 'test_string"'
    if use_a then
      p_str = 'test_stringa'
    end

    if conversion_table.dot_register then
      expect_base = expect_base:gsub('x' .. p_str, 'xtest_string.')
      p_str = 'test_string.'
    end

    if conversion_table.cursor_after then
      expect_base = expect_base:gsub('x' .. p_str .. '\n', p_str .. '\nx')
    end

    -- The 'indent' argument is only used here because a single put with an
    -- indent doesn't require special handling. It doesn't require special
    -- handling because the cursor is never put before the indent, hence
    -- the modification of 'test_stringx"' gives the same overall answer as
    -- modifying '    test_stringx"'.

    -- Only happens when using normal mode command actions.
    if conversion_table.count and conversion_table.count > 1 then
      if not indent then
        indent = ''
      end
      local rep_string = indent .. p_str .. '\n'
      local extra_puts = rep_string:rep(conversion_table.count - 1)
      local orig_string, new_string
      if conversion_table.cursor_after then
        orig_string = indent .. p_str .. '\nx'
        new_string = extra_puts .. orig_string
      else
        orig_string = indent .. 'x' .. p_str .. '\n'
        new_string = orig_string .. extra_puts
      end
      expect_base = expect_base:gsub(orig_string, new_string)
    end
    return expect_base
  end

  local function put_x_last(orig_line, p_str)
    local prev_end, cur_end, cur_start = 0, 0, 0
    while cur_start do
      prev_end = cur_end
      cur_start, cur_end = orig_line:find(p_str, prev_end)
    end
    -- Assume (because that is the only way I call it) that p_str matches
    -- the pattern 'test_string.'
    return orig_line:sub(1, prev_end - 1) .. 'x' .. orig_line:sub(prev_end)
  end

  local function convert_blockwise(
    expect_base,
    conversion_table,
    visual,
    use_b,
    trailing_whitespace
  )
    expect_base = dedent(expect_base)
    local p_str = 'test_string"'
    if use_b then
      p_str = 'test_stringb'
    end

    if conversion_table.dot_register then
      expect_base = expect_base:gsub('(x?)' .. p_str, '%1test_string.')
      -- Looks strange, but the dot is a special character in the pattern
      -- and a literal character in the replacement.
      expect_base = expect_base:gsub('test_stringx.', 'test_stringx.')
      p_str = 'test_string.'
    end

    -- No difference between 'p' and 'P' in visual mode.
    if not visual then
      if conversion_table.put_backwards then
        -- One for the line where the cursor is left, one for all other
        -- lines.
        expect_base = expect_base:gsub('([^x])' .. p_str, p_str .. '%1')
        expect_base = expect_base:gsub('([^x])x' .. p_str, 'x' .. p_str .. '%1')
        if not trailing_whitespace then
          expect_base = expect_base:gsub(' \n', '\n')
          expect_base = expect_base:gsub(' $', '')
        end
      end
    end

    if conversion_table.count and conversion_table.count > 1 then
      local p_pattern = p_str:gsub('%.', '%%.')
      expect_base = expect_base:gsub(p_pattern, p_str:rep(conversion_table.count))
      expect_base =
        expect_base:gsub('test_stringx([b".])', p_str:rep(conversion_table.count - 1) .. '%0')
    end

    if conversion_table.cursor_after then
      if not visual then
        local prev_line
        local rettab = {}
        local prev_in_block = false
        for _, line in pairs(fn.split(expect_base, '\n', 1)) do
          if line:find('test_string') then
            if prev_line then
              prev_line = prev_line:gsub('x', '')
              table.insert(rettab, prev_line)
            end
            prev_line = line
            prev_in_block = true
          else
            if prev_in_block then
              prev_line = put_x_last(prev_line, p_str)
              table.insert(rettab, prev_line)
              prev_in_block = false
            end
            table.insert(rettab, line)
          end
        end
        if prev_line and prev_in_block then
          table.insert(rettab, put_x_last(prev_line, p_str))
        end

        expect_base = table.concat(rettab, '\n')
      else
        expect_base = expect_base:gsub('x(.)', '%1x')
      end
    end

    return expect_base
  end
  -- }}}

  -- Convenience functions {{{
  local function run_normal_mode_tests(
    test_string,
    base_map,
    extra_setup,
    virtualedit_end,
    selection_string
  )
    local function convert_closure(e, c)
      return convert_charwise(e, c, virtualedit_end, selection_string)
    end
    local function expect_normal_creator(expect_base, conversion_table)
      local test_expect = expect_creator(convert_closure, expect_base, conversion_table)
      return function(exception_table, after_redo)
        test_expect(exception_table, after_redo)
        if selection_string then
          if not conversion_table.put_backwards then
            eq(selection_string, fn.getreg('"'))
          end
        else
          eq('test_string"', fn.getreg('"'))
        end
      end
    end
    run_test_variations(
      create_test_defs(
        normal_command_defs,
        base_map,
        create_p_action,
        test_string,
        expect_normal_creator
      ),
      extra_setup
    )
  end -- run_normal_mode_tests()

  local function convert_linewiseer(expect_base, conversion_table)
    return expect_creator(convert_linewise, expect_base, conversion_table)
  end

  local function run_linewise_tests(expect_base, base_command, extra_setup)
    local linewise_test_defs = create_test_defs(
      ex_command_defs,
      base_command,
      create_put_action,
      expect_base,
      convert_linewiseer
    )
    run_test_variations(linewise_test_defs, extra_setup)
  end -- run_linewise_tests()
  -- }}}

  -- Actual tests
  describe('default pasting', function()
    local expect_string = [[
    Ltest_stringx"ine of words 1
    Line of words 2]]
    run_normal_mode_tests(expect_string, 'p')

    run_linewise_tests(
      [[
      Line of words 1
      xtest_string"
      Line of words 2]],
      'put'
    )
  end)

  describe('linewise register', function()
    -- put with 'p'
    local local_ex_command_defs = non_dotdefs(normal_command_defs)
    local base_expect_string = [[
    Line of words 1
    xtest_stringa
    Line of words 2]]
    local function local_convert_linewise(expect_base, conversion_table)
      return convert_linewise(expect_base, conversion_table, nil, true)
    end
    local function expect_lineput(expect_base, conversion_table)
      return expect_creator(local_convert_linewise, expect_base, conversion_table)
    end
    run_test_variations(
      create_test_defs(
        local_ex_command_defs,
        '"ap',
        create_p_action,
        base_expect_string,
        expect_lineput
      )
    )

    -- put with :put
    local linewise_put_defs = non_dotdefs(ex_command_defs)
    base_expect_string = [[
    Line of words 1
    xtest_stringa
    Line of words 2]]
    run_test_variations(
      create_test_defs(
        linewise_put_defs,
        'put a',
        create_put_action,
        base_expect_string,
        convert_linewiseer
      )
    )
  end)

  describe('blockwise register', function()
    local blockwise_put_defs = non_dotdefs(normal_command_defs)
    local test_base = [[
    Lxtest_stringbine of words 1
    Ltest_stringbine of words 2
     test_stringb]]

    local function expect_block_creator(expect_base, conversion_table)
      return expect_creator(function(e, c)
        return convert_blockwise(e, c, nil, true)
      end, expect_base, conversion_table)
    end

    run_test_variations(
      create_test_defs(blockwise_put_defs, '"bp', create_p_action, test_base, expect_block_creator)
    )
  end)

  it('adds correct indentation when put with [p and ]p', function()
    feed('G>>"a]pix<esc>')
    -- luacheck: ignore
    expect([[
    Line of words 1
    	Line of words 2
    	xtest_stringa]])
    feed('uu"a[pix<esc>')
    -- luacheck: ignore
    expect([[
    Line of words 1
    	xtest_stringa
    	Line of words 2]])
  end)

  describe('linewise paste with autoindent', function()
    -- luacheck: ignore
    run_linewise_tests(
      [[
        Line of words 1
        	Line of words 2
        xtest_string"]],
      'put',
      function()
        fn.setline('$', '	Line of words 2')
        -- Set curswant to '8' to be at the end of the tab character
        -- This is where the cursor is put back after the 'u' command.
        fn.setpos('.', { 0, 2, 1, 0, 8 })
        command('set autoindent')
      end
    )
  end)

  describe('put inside tabs with virtualedit', function()
    local test_string = [[
    Line of words 1
       test_stringx"     Line of words 2]]
    run_normal_mode_tests(test_string, 'p', function()
      fn.setline('$', '	Line of words 2')
      command('setlocal virtualedit=all')
      fn.setpos('.', { 0, 2, 1, 2, 3 })
    end)
  end)

  describe('put after the line with virtualedit', function()
    -- luacheck: ignore 621
    local test_string = [[
    Line of words 1  test_stringx"
    	Line of words 2]]
    run_normal_mode_tests(test_string, 'p', function()
      fn.setline('$', '	Line of words 2')
      command('setlocal virtualedit=all')
      fn.setpos('.', { 0, 1, 16, 1, 17 })
    end, true)
  end)

  describe('Visual put', function()
    describe('basic put', function()
      local test_string = [[
      test_stringx" words 1
      Line of words 2]]
      run_normal_mode_tests(test_string, 'v2ep', nil, nil, 'Line of')
    end)
    describe('over trailing newline', function()
      local test_string = 'Line of test_stringx"Line of words 2'
      run_normal_mode_tests(test_string, 'v$p', function()
        fn.setpos('.', { 0, 1, 9, 0, 9 })
      end, nil, 'words 1\n')
    end)
    describe('linewise mode', function()
      local test_string = [[
      xtest_string"
      Line of words 2]]
      local function expect_vis_linewise(expect_base, conversion_table)
        return expect_creator(function(e, c)
          return convert_linewise(e, c, nil, nil)
        end, expect_base, conversion_table)
      end
      run_test_variations(
        create_test_defs(
          normal_command_defs,
          'Vp',
          create_p_action,
          test_string,
          expect_vis_linewise
        ),
        function()
          fn.setpos('.', { 0, 1, 1, 0, 1 })
        end
      )

      describe('with whitespace at bol', function()
        local function expect_vis_lineindented(expect_base, conversion_table)
          local test_expect = expect_creator(function(e, c)
            return convert_linewise(e, c, nil, nil, '    ')
          end, expect_base, conversion_table)
          return function(exception_table, after_redo)
            test_expect(exception_table, after_redo)
            if not conversion_table.put_backwards then
              eq('Line of words 1\n', fn.getreg('"'))
            end
          end
        end
        local base_expect_string = [[
            xtest_string"
        Line of words 2]]
        run_test_variations(
          create_test_defs(
            normal_command_defs,
            'Vp',
            create_p_action,
            base_expect_string,
            expect_vis_lineindented
          ),
          function()
            feed('i    test_string.<esc>u')
            fn.setreg('"', '    test_string"', 'v')
          end
        )
      end)
    end)

    describe('blockwise visual mode', function()
      local test_base = [[
        test_stringx"e of words 1
        test_string"e of words 2]]

      local function expect_block_creator(expect_base, conversion_table)
        local test_expect = expect_creator(function(e, c)
          return convert_blockwise(e, c, true)
        end, expect_base, conversion_table)
        return function(e, c)
          test_expect(e, c)
          if not conversion_table.put_backwards then
            eq('Lin\nLin', fn.getreg('"'))
          end
        end
      end

      local select_down_test_defs = create_test_defs(
        normal_command_defs,
        '<C-v>jllp',
        create_p_action,
        test_base,
        expect_block_creator
      )
      run_test_variations(select_down_test_defs)

      -- "." repeat of an upward visual block put applies at the restored cursor, so the put text
      -- lands elsewhere: skip the position check after redo.
      local undo_redo_no = map(function(table)
        local rettab = copy_def(table)
        if not rettab[4] then
          rettab[4] = {}
        end
        rettab[4].redo_position = true
        return rettab
      end, normal_command_defs)

      -- Selection direction doesn't matter
      run_test_variations(
        create_test_defs(
          undo_redo_no,
          '<C-v>kllp',
          create_p_action,
          test_base,
          expect_block_creator
        ),
        function()
          fn.setpos('.', { 0, 2, 1, 0, 1 })
        end
      )

      describe('blockwise cursor after undo', function()
        -- Undo and CTRL-R restore the pre-change cursor position, even for an upward selection
        -- (the harness only covers "." redo, not CTRL-R).
        local function assertion_creator(_, _)
          return function(_, _)
            feed('u')
            -- Have to use feed('u') here to set curswant, because
            -- ex_undo() doesn't do that.
            eq({ 0, 2, 1, 0, 1 }, fn.getcurpos())
            feed('<C-r>')
            eq({ 0, 2, 1, 0, 1 }, fn.getcurpos())
          end
        end

        run_test_variations(
          create_test_defs(undo_redo_no, '<C-v>kllp', create_p_action, test_base, assertion_creator),
          function()
            fn.setpos('.', { 0, 2, 1, 0, 1 })
          end
        )
      end)
    end)

    describe("with 'virtualedit'", function()
      describe('splitting a tab character', function()
        local base_expect_string = [[
        Line of words 1
          test_stringx"     Line of words 2]]
        run_normal_mode_tests(base_expect_string, 'vp', function()
          fn.setline('$', '	Line of words 2')
          command('setlocal virtualedit=all')
          fn.setpos('.', { 0, 2, 1, 2, 3 })
        end, nil, ' ')
      end)
      describe('after end of line', function()
        local base_expect_string = [[
        Line of words 1  test_stringx"
        Line of words 2]]
        run_normal_mode_tests(base_expect_string, 'vp', function()
          command('setlocal virtualedit=all')
          fn.setpos('.', { 0, 1, 16, 2, 18 })
        end, true, ' ')
      end)
    end)
  end)

  describe('. register special tests', function()
    -- luacheck: ignore 621
    before_each(reset)
    it('applies control character actions', function()
      feed('i<C-t><esc>u')
      expect([[
      Line of words 1
      Line of words 2]])
      feed('".p')
      expect([[
      	Line of words 1
      Line of words 2]])
      feed('u1go<C-v>j".p')
      eq(
        [[
	ine of words 1
	ine of words 2]],
        curbuf_contents()
      )
    end)

    -- Asserts whether `keys` makes Nvim beep.
    local function bell_test(keys, should_ring)
      local cmd = 'normal! ' .. keys
      if should_ring then
        eq(0, fn.assert_beeps(cmd))
      else
        eq(0, fn.assert_nobeep(cmd))
      end
    end

    it('should not ring the bell with gp at end of line', function()
      bell_test('$".gp')

      -- Even if the last character is a multibyte character.
      reset()
      fn.setline(1, 'helloม')
      bell_test('$".gp')
    end)

    it('should not ring the bell with gp and end of file', function()
      fn.setpos('.', { 0, 2, 1, 0 })
      bell_test('$vl".gp')
    end)

    it('should ring the bell when deleting if not appropriate', function()
      t.skip(t.is_os('bsd'), 'crashes on freebsd')

      command('goto 2')
      feed('i<bs><esc>')
      expect([[
      ine of words 1
      Line of words 2]])
      bell_test('".P', true)
    end)

    it('should restore cursor position after undo of ".p', function()
      local origpos = fn.getcurpos()
      feed('".pu')
      eq(origpos, fn.getcurpos())
    end)

    it("should be unaffected by 'autoindent' with V\".2p", function()
      command('set autoindent')
      feed('i test_string.<esc>u')
      feed('V".2p')
      expect([[
       test_string.
       test_string.
      Line of words 2]])
    end)
  end)
end)

describe('put of the . register when nothing has been inserted', function()
  -- E29 fails the put: like a put of an empty named register, it changes nothing else and ends
  -- Visual mode. Unlike one, it adds no undo step, as nothing is read or put.
  before_each(function()
    clear()
    exec([=[
      let [g:pre, g:post, g:rc, g:ro, g:log] = [0, 0, [], 0, []]
      autocmd TextPutPre * let g:pre += 1 | call add(g:rc, v:event.regcontents)
      autocmd TextPutPost * let g:post += 1
      autocmd FileChangedRO * let g:ro += 1
      autocmd ModeChanged * call add(g:log, v:event.old_mode .. ':' .. v:event.new_mode)
      inoremap <F2> <Cmd>call add(g:log, 'F2:' .. mode() .. ':' .. col('.'))<CR>
      noremap <F3> <Cmd>call add(g:log, 'F3:' .. mode(1))<CR>
      call setline(1, ['abcd', 'efgh'])
      call cursor(1, 2)
      let &undolevels = &undolevels
      let g:seq = undotree().seq_last
    ]=])
  end)

  local function state()
    return {
      lines = api.nvim_buf_get_lines(0, 0, -1, true),
      cursor = api.nvim_win_get_cursor(0),
      mode = api.nvim_get_mode().mode,
      undo = eval('undotree().seq_last - g:seq'),
      msgs = filter(function(s)
        return s:find('^[EW]%d') ~= nil
      end, vim.split(exec_capture('messages'), '\n')),
      events = eval('[g:pre, g:post, g:rc, g:ro]'),
      log = eval('g:log'),
    }
  end

  local E29 = 'E29: No inserted text yet'
  for _, case in ipairs({
    { '".p' },
    { '".gp' },
    { '".gP' },
    { '".p', setup = 'setlocal readonly nomodified' },
    { '".p', setup = 'setlocal nomodifiable' },
    { ':put .<CR>', log = { 'n:c', 'c:n' } },
    { ':silent! put .<CR>', msgs = {}, log = { 'n:c', 'c:n' } },
    { ':silent! iput .<CR>', msgs = {}, log = { 'n:c', 'c:n' } },
    {
      ':try | put . | catch | call add(g:log, v:exception) | endtry<CR>',
      msgs = {},
      -- The caught E29 aborts the autocommands that follow TextPutPre.
      events = { 1, 0, { {} }, 0 },
      log = { 'n:c', 'c:n', 'Vim(put):' .. E29 },
    },
    {
      'A<Cmd>put .<CR><F2>z<Esc>',
      lines = { 'abcdz', 'efgh' },
      cursor = { 1, 4 },
      undo = 1,
      log = { 'n:i', 'F2:i:5', 'i:n' },
    },
    { 'vl".p<F3>', cursor = { 1, 2 }, log = { 'n:v', 'v:n', 'F3:n' } },
    { '<C-v>l".p<F3>', cursor = { 1, 2 }, log = { 'n:\22', '\22:n', 'F3:n' } },
    -- Like "V"zp" with an empty register z, this deletes the selected line.
    {
      'V".p<F3>',
      lines = { 'efgh' },
      cursor = { 1, 0 },
      undo = 1,
      log = { 'n:V', 'V:n', 'F3:n' },
    },
    {
      'V2".p<F3>',
      lines = { 'efgh' },
      cursor = { 1, 0 },
      undo = 1,
      log = { 'n:V', 'V:n', 'F3:n' },
    },
  }) do
    local name = case.setup and ('%s with %s'):format(case[1], case.setup) or case[1]
    it(('fails %s with E29 and changes nothing else'):format(name), function()
      if case.setup then
        command(case.setup)
      end
      feed(case[1])
      eq({
        lines = case.lines or { 'abcd', 'efgh' },
        cursor = case.cursor or { 1, 1 },
        mode = 'n',
        undo = case.undo or 0,
        msgs = case.msgs or { E29 },
        events = case.events or { 1, 1, { {} }, 0 },
        log = case.log or {},
      }, state())
    end)
  end

  it('shows E29 and removes the Visual highlight', function()
    local screen = Screen.new(30, 4)
    feed('vl')
    screen:expect([[
      a{17:b^c}d                          |
      efgh                          |
      {1:~                             }|
      {5:-- VISUAL --}                  |
    ]])
    feed('".p')
    screen:expect([[
      ab^cd                          |
      efgh                          |
      {1:~                             }|
      {9:E29: No inserted text yet}     |
    ]])
  end)

  it('fails in a terminal buffer with E29 and ends Visual mode', function()
    command('enew')
    exec_lua(function()
      _G.input = ''
      vim.api.nvim_open_term(0, {
        on_input = function(_, _, _, data)
          _G.input = _G.input .. data
        end,
      })
    end)
    local lines = api.nvim_buf_get_lines(0, 0, -1, true)
    command('let g:log = []')
    feed('v".p<F3>')
    eq({
      lines = lines,
      mode = 'nt',
      msgs = { E29 },
      events = { 1, 1, { {} }, 0 },
      log = { 'nt:v', 'v:nt', 'F3:nt' },
      input = '',
    }, {
      lines = api.nvim_buf_get_lines(0, 0, -1, true),
      mode = api.nvim_get_mode().mode,
      msgs = state().msgs,
      events = eval('[g:pre, g:post, g:rc, g:ro]'),
      log = eval('g:log'),
      input = exec_lua('return _G.input'),
    })
  end)

  it('keeps the marks under :lockmarks', function()
    for _, cmd in ipairs({ 'lockmarks put .', 'lockmarks normal! ".p' }) do
      fn.setpos("'[", { 0, 2, 2, 0 })
      fn.setpos("']", { 0, 2, 3, 0 })
      feed((':%s<CR>'):format(cmd))
      eq(
        { { 0, 2, 2, 0 }, { 0, 2, 3, 0 }, E29 },
        { fn.getpos("'["), fn.getpos("']"), eval('v:errmsg') },
        cmd
      )
    end
  end)
end)

describe('put refused before TextPutPre', function()
  -- A put refused by 'modifiable', the sandbox, the text lock or a special register with no
  -- value ends like a put of an empty register (E353): it ends Visual mode and keeps '[ and ']
  -- under :lockmarks. Unlike one, it fires no TextPut events.
  before_each(function()
    clear()
    exec([=[
      call setreg('a', 'xyz', 'c')
      call setreg('b', 'LINE', 'l')
      call setreg('z', [], 'c')
      let [g:tp, g:log] = [[], []]
      autocmd TextPutPre * call add(g:tp, 'Pre')
      autocmd TextPutPost * call add(g:tp, 'Post')
      autocmd ModeChanged * call add(g:log, v:event.old_mode .. ':' .. v:event.new_mode)
      noremap <F3> <Cmd>call add(g:log, 'F3:' .. mode(1))<CR>
      func PutExpr(cmd)
        exe a:cmd
        return ''
      endfunc
      nnoremap <expr> <F2> PutExpr('lockmarks put a')
      call setline(1, ['abcdef', 'ghijkl'])
      call setpos("'[", [0, 1, 1, 0])
      call setpos("']", [0, 2, 3, 0])
      call cursor(1, 2)
    ]=])
  end)

  local function state()
    return {
      lines = api.nvim_buf_get_lines(0, 0, -1, true),
      cursor = api.nvim_win_get_cursor(0),
      mode = api.nvim_get_mode().mode,
      marks = { fn.getpos("'["), fn.getpos("']") },
      tp = eval('g:tp'),
      log = eval('g:log'),
      err = eval('v:errmsg'),
    }
  end

  local E21 = "E21: Cannot make changes, 'modifiable' is off"
  local E32 = 'E32: No file name'
  local E353 = 'E353: Nothing in register z'
  local deleted = { 'adef', 'ghijkl' }

  for _, case in ipairs({
    { 'vl"ap', E21, nomodifiable = true },
    { 'V"ap', E21, nomodifiable = true, cursor = { 1, 0 }, log = { 'n:V', 'V:n', 'F3:n' } },
    { '<C-v>jl"ap', E21, nomodifiable = true, log = { 'n:\22', '\22:n', 'F3:n' } },
    { 'vl"bp', E21, nomodifiable = true },
    { '<Cmd>sandbox normal! vl"ap<CR>', 'E48: Not allowed in sandbox' },
    -- Like a put of an empty register, these first delete the selection.
    { 'vl"%p', E32, lines = deleted },
    { 'vl"#p', 'E23: No alternate file', lines = deleted },
    { 'vl":p', 'E30: No previous command line', lines = deleted },
    { 'vl"/p', 'E35: No previous regular expression', lines = deleted },
    {
      'vl"=nosuchvar<CR>p',
      'E121: Undefined variable: nosuchvar',
      lines = deleted,
      log = { 'n:v', 'v:c', 'c:v', 'v:n', 'F3:n' },
    },
    { 'vl"%p', E32, col = 5, lines = { 'abcd', 'ghijkl' }, cursor = { 1, 3 } },
    -- The next put goes after the deleted text instead of replacing a leftover selection.
    { 'vl"%p"ap', E32, lines = { 'adxyzef', 'ghijkl' }, cursor = { 1, 4 }, tp = { 'Pre', 'Post' } },
    { 'vl<Cmd>put %<CR>', E32, cursor = { 1, 2 } },
    { 'vl"zp', E353, lines = deleted, tp = { 'Pre', 'Post' } },
    { 'vl<Cmd>put z<CR>', E353, cursor = { 1, 2 }, tp = { 'Pre', 'Post' } },
  }) do
    local name = case[1]
      .. (case.nomodifiable and ' in a nomodifiable buffer' or '')
      .. (case.col and (' at column %d'):format(case.col) or '')
    it(('ends Visual mode when %s fails with %s'):format(name, case[2]:match('^E%d+')), function()
      fn.cursor(1, case.col or 2)
      if case.nomodifiable then
        command('setlocal nomodifiable')
      end
      feed(case[1] .. '<F3>')
      local s = state()
      s.marks = nil
      eq({
        lines = case.lines or { 'abcdef', 'ghijkl' },
        cursor = case.cursor or { 1, 1 },
        mode = 'n',
        tp = case.tp or {},
        log = case.log or { 'n:v', 'v:n', 'F3:n' },
        err = case[2],
      }, s)
    end)
  end

  for _, case in ipairs({
    { '<Cmd>lockmarks normal! "ap<CR>', E21, nomodifiable = true },
    { '<F2>', 'E565: Not allowed to change text or change window' },
    { '<Cmd>lockmarks normal! "%p<CR>', E32 },
    { '<Cmd>lockmarks put %<CR>', E32 },
    { '<Cmd>lockmarks normal! "zp<CR>', E353, tp = { 'Pre', 'Post' } },
    { '<Cmd>lockmarks put z<CR>', E353, tp = { 'Pre', 'Post' } },
  }) do
    local name = case[1] == '<F2>' and ':lockmarks put a under the text lock' or case[1]
    if case.nomodifiable then
      name = name .. ' in a nomodifiable buffer'
    end
    it(('keeps the marks when %s fails with %s'):format(name, case[2]:match('^E%d+')), function()
      fn.cursor(1, 5)
      if case.nomodifiable then
        command('setlocal nomodifiable')
      end
      feed(case[1])
      local s = state()
      s.log = nil
      eq({
        lines = { 'abcdef', 'ghijkl' },
        cursor = { 1, 4 },
        mode = 'n',
        marks = { { 0, 1, 1, 0 }, { 0, 2, 3, 0 } },
        tp = case.tp or {},
        err = case[2],
      }, s)
    end)
  end

  it('keeps Visual mode and the marks when nvim_put() fails under :lockmarks', function()
    command('setlocal nomodifiable')
    feed('vl<Cmd>lockmarks lua _G.r = { pcall(vim.api.nvim_put, { "x" }, "c", true, true) }<CR>')
    eq({
      mode = 'v',
      marks = { { 0, 1, 1, 0 }, { 0, 2, 3, 0 } },
      r = { false, 'Vim:' .. E21 },
    }, {
      mode = api.nvim_get_mode().mode,
      marks = { fn.getpos("'["), fn.getpos("']") },
      r = exec_lua('return _G.r'),
    })
  end)

  it('removes the Visual highlight when a put that changes no text fails', function()
    local screen = Screen.new(30, 4)
    feed('vl')
    screen:expect([[
      a{17:b^c}def                        |
      ghijkl                        |
      {1:~                             }|
      {5:-- VISUAL --}                  |
    ]])
    feed('<Cmd>put %<CR>')
    screen:expect([[
      ab^cdef                        |
      ghijkl                        |
      {1:~                             }|
      {9:E32: No file name}             |
    ]])
  end)
end)

describe(':put of the . register outside Normal mode', function()
  -- The put inserts the text with Normal-mode commands. Like :normal, it then restores the state
  -- of its caller, so it ends like a put of register a holding the same text.
  before_each(function()
    clear()
    exec([=[
      func Rec()
        call add(g:modes, mode(1) .. ':' .. line('.') .. ',' .. col('.'))
      endfunc
      let [g:modes, g:last_mode] = [[], '']
      autocmd ModeChanged * let g:last_mode = v:event.new_mode
      cnoremap <F6> g:typed
      inoremap <F4> <Cmd>call Rec()<CR>
      nnoremap <F4> <Cmd>call Rec()<CR>
    ]=])
  end)

  -- Inserts {text}, so that the . register holds it, and sets register a to the same text.
  local function setup(text, lines)
    command(([[exe "normal! i%s\<Esc>"]]):format(text))
    fn.setreg('a', text, 'c')
    fn.setline(1, lines)
    fn.cursor(1, 2)
    fn.setreg('"', 'unnamed')
  end

  local function get_lines()
    return api.nvim_buf_get_lines(0, 0, -1, true)
  end

  -- <F2> puts and calls Rec(), which records mode(1) and the cursor; <F4> calls Rec() in Insert
  -- and Normal mode. The results are those of :put and :put!.
  for _, case in ipairs({
    {
      'from charwise Visual mode',
      'vl<F2>',
      put = { lines = { 'abcd', 'xy', 'efgh' }, modes = 'n:2,1' },
      bang = { lines = { 'xy', 'abcd', 'efgh' }, modes = 'n:1,1' },
    },
    {
      'from charwise Visual mode when the text is a motion',
      'vl<F2>',
      text = 'jq',
      put = { lines = { 'abcd', 'jq', 'efgh' }, modes = 'n:2,1' },
      bang = { lines = { 'jq', 'abcd', 'efgh' }, modes = 'n:1,1' },
    },
    {
      'from linewise Visual mode',
      'V<F2>',
      put = { lines = { 'abcd', 'xy', 'efgh' }, modes = 'n:2,1' },
      bang = { lines = { 'xy', 'abcd', 'efgh' }, modes = 'n:1,1' },
    },
    {
      'from blockwise Visual mode',
      '<C-V>j<F2>',
      put = { lines = { 'abcd', 'efgh', 'xy' }, modes = 'n:3,1' },
      bang = { lines = { 'abcd', 'xy', 'efgh' }, modes = 'n:2,1' },
    },
    {
      'from Select mode',
      'gh<F2>',
      put = { lines = { 'abcd', 'xy', 'efgh' }, modes = 'n:2,1' },
      bang = { lines = { 'xy', 'abcd', 'efgh' }, modes = 'n:1,1' },
    },
    -- The put is the motion of the operator, which starts at line 1, column 2 even after :put!.
    {
      'as the motion of an operator',
      'd<F2>',
      put = { lines = { 'a', 'xy', 'efgh' }, modes = 'no:2,1', unnamed = { 'bcd' } },
      bang = { lines = { 'y', 'abcd', 'efgh' }, modes = 'no:1,1', unnamed = { 'x' } },
    },
    {
      'as the motion of an operator with a count',
      '2d<F2>',
      put = { lines = { 'a', 'xy', 'efgh' }, modes = 'no:2,1', unnamed = { 'bcd' } },
      bang = { lines = { 'y', 'abcd', 'efgh' }, modes = 'no:1,1', unnamed = { 'x' } },
    },
    {
      'as a forced charwise motion',
      'dv<F2>',
      put = { lines = { 'ay', 'efgh' }, modes = 'nov:2,1', unnamed = { 'bcd', 'x' } },
      bang = { lines = { '', 'abcd', 'efgh' }, modes = 'nov:1,1', unnamed = { 'xy' } },
    },
    {
      'from Command-line mode',
      ':<F2>let <F6> = 1<CR>',
      typed = 1,
      put = { lines = { 'abcd', 'xy', 'efgh' }, modes = 'c:2,1' },
      bang = { lines = { 'xy', 'abcd', 'efgh' }, modes = 'c:1,1' },
    },
    {
      'from Insert mode',
      'A<Cmd>{put}<CR><F4>z<Esc>',
      put = { lines = { 'abcd', 'zxy', 'efgh' }, modes = 'i:2,1' },
      bang = { lines = { 'zxy', 'abcd', 'efgh' }, modes = 'i:1,1' },
    },
    {
      'from Insert mode',
      'A<Cmd>{put}<CR><F4>z<Esc>',
      cmd = 'iput',
      put = { lines = { 'abcd', 'zxy', 'efgh' }, modes = 'i:2,1' },
      bang = { lines = { 'zxy', 'abcd', 'efgh' }, modes = 'i:1,1' },
    },
    {
      'from Replace mode',
      'R<Cmd>{put}<CR><F4>z<Esc>',
      put = { lines = { 'abcd', 'zy', 'efgh' }, modes = 'R:2,1' },
      bang = { lines = { 'zy', 'abcd', 'efgh' }, modes = 'R:1,1' },
    },
    -- The rest of the command line runs before Insert mode resumes.
    {
      'after i_CTRL-O',
      'iq<C-O>:{put} | call Rec()<CR><F4>z<Esc><F4>',
      text = 'q',
      put = { lines = { 'aqbcd', 'zq', 'efgh' }, modes = 'niI:2,1;i:2,1;n:2,1' },
      bang = { lines = { 'zq', 'aqbcd', 'efgh' }, modes = 'niI:1,1;i:1,1;n:1,1' },
    },
  }) do
    for _, bang in ipairs({ '', '!' }) do
      for _, reg in ipairs({ '.', 'a' }) do
        local put = ('%s%s %s'):format(case.cmd or 'put', bang, reg)
        it(('%s %s'):format(put, case[1]), function()
          setup(case.text or 'xy', { 'abcd', 'efgh' })
          exec((([=[
            xnoremap <F2> <Cmd>{put}<CR><Cmd>call Rec()<CR>
            snoremap <F2> <Cmd>{put}<CR><Cmd>call Rec()<CR>
            cnoremap <F2> <Cmd>{put}<CR><Cmd>call Rec()<CR>
            onoremap <F2> <Cmd>{put}<Bar>call Rec()<CR>
          ]=]):gsub('{put}', put)))
          feed((case[2]:gsub('{put}', put)))
          local want = bang == '' and case.put or case.bang
          eq({
            lines = want.lines,
            modes = want.modes,
            unnamed = want.unnamed or { 'unnamed' },
            typed = case.typed or 0,
            mode = { mode = 'n', blocking = false },
            last_mode = 'n',
          }, {
            lines = get_lines(),
            modes = table.concat(eval('g:modes'), ';'),
            unnamed = fn.getreg('"', 1, 1),
            typed = eval('get(g:, "typed", 0)'),
            mode = api.nvim_get_mode(),
            last_mode = eval('g:last_mode'),
          })
        end)
      end
    end
  end

  -- The mode right after the put, as a UI typing the keys or a plugin running :put sees it.
  for _, case in ipairs({
    { 'A<Cmd>{put}<CR>', 'i', { 'abcd', 'zxy', 'efgh' } },
    { 'R<Cmd>{put}<CR>', 'R', { 'abcd', 'zy', 'efgh' } },
    { 'A', 'i', { 'abcd', 'zxy', 'efgh' }, api = true },
  }) do
    for _, reg in ipairs({ '.', 'a' }) do
      local put = 'put ' .. reg
      local keys = case[1]:gsub('{put}', put)
      local name = case.api and ('%s, then nvim_command("%s")'):format(keys, put) or keys
      it(('stays in mode %s after %s'):format(case[2], name), function()
        setup('xy', { 'abcd', 'efgh' })
        feed(keys)
        if case.api then
          command(put)
        end
        eq(
          { { mode = case[2], blocking = false }, case[2], case[2] },
          { api.nvim_get_mode(), fn.mode(1), eval('g:last_mode') }
        )
        feed('z<Esc>')
        eq(case[3], get_lines())
      end)
    end
  end

  for _, reg in ipairs({ '.', 'a' }) do
    for _, case in ipairs({
      { '"%sp', { 'aqbqcd', 'efgh' } },
      { 'vl"%sp', { 'aqqd', 'efgh' } },
    }) do
      local keys = case[1]:format(reg)
      it(('resumes Insert mode after i_CTRL-O %s'):format(keys), function()
        setup('q', { 'abcd', 'efgh' })
        feed('iq<C-O>' .. keys)
        eq(
          { { mode = 'i', blocking = false }, 'i', case[2] },
          { api.nvim_get_mode(), eval('g:last_mode'), get_lines() }
        )
      end)
    end

    it(('shows the mode message after <Cmd>put %s in Insert mode'):format(reg), function()
      local screen = Screen.new(30, 5)
      setup('xy', { 'cc', 'dd' })
      command(('inoremap <F2> <Cmd>put %s<CR>'):format(reg))
      feed('A<F2>')
      screen:expect({
        grid = [[
          cc                            |
          ^xy                            |
          dd                            |
          {1:~                             }|
          {5:-- INSERT --}                  |
        ]],
        mode = 'insert',
      })
    end)

    it(('shows the command line after <Cmd>put %s in Command-line mode'):format(reg), function()
      local screen = Screen.new(30, 5)
      setup('xy', { 'cc', 'dd' })
      command(('cnoremap <F2> <Cmd>put %s<CR>'):format(reg))
      feed(':let x<F2>')
      screen:expect({
        grid = [[
          cc                            |
          dd                            |
          {1:~                             }|*2
          :let x^                        |
        ]],
        mode = 'cmdline_normal',
      })
    end)

    it(('shows the messages after :put %s'):format(reg), function()
      local screen = Screen.new(40, 8)
      setup('xy', { 'cc', 'dd' })
      feed((':put %s | echo "one" | echo "two"<CR>'):format(reg))
      screen:expect([[
        cc                                      |
        dd                                      |
        {1:~                                       }|*2
        {3:                                        }|
        one                                     |
        two                                     |
        {6:Press ENTER or type command to continue}^ |
      ]])
    end)

    it(('shows the messages before and after :put %s'):format(reg), function()
      local screen = Screen.new(40, 8)
      setup('xy', { 'cc', 'dd' })
      feed((':echo "zero" | put %s | echo "one"<CR>'):format(reg))
      screen:expect([[
        cc                                      |
        dd                                      |
        {1:~                                       }|*2
        {3:                                        }|
        zero                                    |
        one                                     |
        {6:Press ENTER or type command to continue}^ |
      ]])
    end)
  end
end)
