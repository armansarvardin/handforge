-- handforge: no AI completion or AI editing in this project.
-- lazy.nvim loads this project-local spec when `local_spec` is on (the
-- default); it may ask you to trust the file first. Installed by handforge;
-- do not edit.

-- LazyVim's copilot-native extra completes through the built-in LSP client
-- and the `copilot` language server: stop that server in this project.
vim.api.nvim_create_autocmd("LspAttach", {
  group = vim.api.nvim_create_augroup("handforge_no_ai", { clear = true }),
  callback = function(args)
    local client = vim.lsp.get_client_by_id(args.data.client_id)
    if client and client.name == "copilot" then
      vim.schedule(function()
        vim.lsp.stop_client(client.id)
      end)
    end
  end,
})

return {
  { "zbirenbaum/copilot.lua", enabled = false },
  { "zbirenbaum/copilot-cmp", enabled = false },
  { "fang2hou/blink-copilot", enabled = false },
  { "github/copilot.vim", enabled = false },
  { "CopilotC-Nvim/CopilotChat.nvim", enabled = false },
  { "supermaven-inc/supermaven-nvim", enabled = false },
  { "Exafunction/codeium.nvim", enabled = false },
  { "Exafunction/windsurf.nvim", enabled = false },
  { "Exafunction/codeium.vim", enabled = false },
  { "tzachar/cmp-tabnine", enabled = false },
  { "codota/tabnine-nvim", enabled = false },
  { "yetone/avante.nvim", enabled = false },
  { "folke/sidekick.nvim", enabled = false },
  { "olimorris/codecompanion.nvim", enabled = false },
  { "milanglacier/minuet-ai.nvim", enabled = false },
  { "coder/claudecode.nvim", enabled = false },
}
