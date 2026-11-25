local M = {}

function M.check()
  local health = vim.health
  health.start('Nero build and runtime')
  local info = require('nero').info()
  health.info(
    ('Nero %s (%s), source dirty: %s'):format(info.version, info.commit, info.source_dirty)
  )
  health.info('Neovim baseline: ' .. info.neovim_baseline)
  health.info(
    ('%s; %s; %s; opt-level=%s'):format(info.target, info.rustc, info.profile, info.opt_level)
  )
  health.info('Executable: ' .. info.executable)
  health.info('Runtime: ' .. (info.runtime or '(unset)'))
  if not info.runtime or not vim.uv.fs_stat(info.runtime .. '/lua/nero/init.lua') then
    health.error('Nero runtime is missing; reinstall the matching binary and runtime')
  end
  local expected = vim.fs.dirname(vim.fs.dirname(info.executable)) .. '/share/nvim/runtime'
  if vim.uv.fs_stat(expected) and vim.uv.fs_realpath(expected) ~= info.runtime then
    health.warn('VIMRUNTIME differs from the runtime beside this executable: ' .. expected)
  end
  if info.installation then
    if info.installation.valid then
      health.ok('Installation manifest: ' .. info.installation.manifest)
      health.info(
        'Verify file hashes with: cargo xtask install-check --prefix <installation prefix>'
      )
    else
      health.error('Invalid installation manifest: ' .. info.installation.manifest)
    end
  else
    health.info('No managed installation manifest (source build or manual installation)')
  end

  health.start('Terminal backend')
  health.ok('Active backend: ' .. info.terminal_backend)
  if info.ghostty then
    local g = info.ghostty
    health.info('libghostty-vt version: ' .. g.version)
    health.info('Build link directory: ' .. g.link_directory)
    if g.loaded_path then
      health.ok('Loaded library: ' .. g.loaded_path)
    else
      health.warn('The loader did not provide the library path')
    end
    health.info('Nero compatibility flags: ' .. g.compatibility_flags)
    for _, capability in ipairs({
      { 1, 'Erased-cell colors' },
      { 2, 'Inactive primary-screen resize' },
      { 4, 'U+FEFF display spans' },
      { 8, 'Insert/delete-line cursor column' },
    }) do
      if bit.band(g.compatibility_flags, capability[1]) ~= 0 then
        health.ok(capability[2] .. ': available')
      else
        health.warn(capability[2] .. ': compatibility extension unavailable')
      end
    end
    health.info(
      'Library Kitty graphics support: '
        .. (g.kitty_graphics == nil and 'unknown' or tostring(g.kitty_graphics))
    )
    health.warn('Experimental backend; see src/nvim/vterm/GHOSTTY.md for remaining differences')
  end
  health.info('Image rendering in Nero: unavailable')
end

return M
