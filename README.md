# Holtz Terminal

Terminal com abas no estilo do Windows Terminal, feito em Rust com
[GPUI](https://crates.io/crates/gpui) (a UI do Zed). Abre shell local, distros
do WSL e conexões SSH.

- **Emulação:** `alacritty_terminal` (VT/xterm, 256 cores e truecolor, tela
  alternativa, bracketed paste, modos de mouse).
- **Processo:** PTY no Unix, ConPTY no Windows.
- **SSH:** usa o cliente OpenSSH do sistema (`ssh` / `ssh.exe`), então chaves,
  `ssh-agent`, `ProxyJump` e `~/.ssh/config` funcionam como no terminal comum.
- **WSL:** cada distro vira um perfil (`wsl.exe -d <distro>`), detectado com
  `wsl.exe -l -q` no Windows.

## Compilar e rodar

```sh
cargo run --release
```

No Linux é preciso ter as bibliotecas de X11/Wayland, xkbcommon, fontconfig e
um driver Vulkan. No Windows basta o toolchain MSVC.

## Releases

O workflow [.github/workflows/release.yml](.github/workflows/release.yml)
compila para Linux (x86_64), Windows (x86_64) e macOS (universal) e publica o
release ao receber uma tag `v*`:

```sh
git tag v0.1.0
git push origin v0.1.0
```

Tags com hífen (`v0.2.0-beta.1`) viram pre-release. Rodando o workflow à mão
(aba Actions → Release → Run workflow), ele só compila e deixa os pacotes como
artifacts, sem criar release.

## Atalhos

| Ação                              | Atalho                          |
| --------------------------------- | ------------------------------- |
| Nova aba (perfil padrão)          | `Ctrl+Shift+T`                  |
| Nova aba com o perfil N           | `Ctrl+Shift+1…9`                |
| Menu de perfis                    | `Ctrl+Shift+Espaço` ou botão ⌄  |
| Conexão SSH rápida                | `Ctrl+Shift+O`                  |
| Fechar aba                        | `Ctrl+Shift+W` ou clique do meio |
| Próxima / anterior                | `Ctrl+Tab` / `Ctrl+Shift+Tab`   |
| Ir para a aba N (9 = última)      | `Ctrl+Alt+1…9`                  |
| Copiar                            | `Ctrl+C` com seleção, `Ctrl+Shift+C` |
| Colar                             | `Ctrl+V`, `Ctrl+Shift+V`, `Shift+Insert` |
| Botão direito                     | copia a seleção, ou cola        |
| Selecionar tudo                   | `Ctrl+Shift+A`                  |
| Rolar histórico                   | `Shift+PageUp/PageDown`, roda do mouse |
| Limpar histórico                  | `Ctrl+Shift+K`                  |
| Fonte maior / menor / padrão      | `Ctrl+=` / `Ctrl+-` / `Ctrl+0`  |
| Abrir configurações               | `Ctrl+,`                        |

Clique duplo seleciona a palavra e triplo seleciona a linha. Quando o programa
usa o mouse (vim, htop, tmux), segure `Shift` para selecionar texto.

Se o processo sair com código 0, a aba fecha sozinha. Com outro código (por
exemplo, falha de SSH), a mensagem fica visível até você apertar Enter.

## Configuração

O arquivo é criado na primeira execução:

- Windows: `%APPDATA%\holtz-terminal\settings.json`
- Linux: `~/.config/holtz-terminal/settings.json`
- macOS: `~/Library/Application Support/holtz-terminal/settings.json`

```json
{
  "font_family": "Cascadia Mono",
  "font_size": 14.0,
  "line_height": 1.25,
  "scrollback": 10000,
  "default_profile": "Ubuntu",
  "detect_wsl": true,
  "detect_ssh_config": true,
  "theme": {
    "background": "#0c0c0c",
    "foreground": "#cccccc",
    "cursor": "#ffffff",
    "selection": "#264f78",
    "ansi": ["#0c0c0c", "#c50f1f", "...16 cores..."]
  },
  "profiles": [
    { "name": "PowerShell", "type": "local" },
    { "name": "cmd", "type": "local", "command": "cmd.exe" },
    { "name": "Ubuntu (root)", "type": "wsl", "distro": "Ubuntu", "user": "root" },
    {
      "name": "Produção",
      "type": "ssh",
      "host": "prod.exemplo.com",
      "user": "deploy",
      "port": 2222,
      "identity_file": "~/.ssh/prod_ed25519",
      "extra_args": ["-o", "ServerAliveInterval=30"]
    }
  ]
}
```

Distros do WSL e cada `Host` sem curinga do `~/.ssh/config` entram no menu
automaticamente. Para desligar isso, use `detect_wsl` e `detect_ssh_config`.
As alterações valem ao reabrir o terminal.

## Estrutura

| Arquivo             | Conteúdo                                                   |
| ------------------- | ---------------------------------------------------------- |
| `src/main.rs`       | inicialização, janela e atalhos                            |
| `src/workspace.rs`  | barra de título, abas, menu de perfis, SSH rápido          |
| `src/terminal.rs`   | PTY, eventos do emulador, desenho da grade, mouse/seleção  |
| `src/keys.rs`       | teclas → sequências de escape do xterm                     |
| `src/config.rs`     | `settings.json`, perfis, detecção de WSL e `~/.ssh/config` |
| `src/text_field.rs` | campo de texto do diálogo de SSH rápido                    |
