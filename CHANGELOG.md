# Changelog

Todas as mudanças notáveis deste projeto serão documentadas neste arquivo.

O formato é baseado em [Keep a Changelog](https://keepachangelog.com/pt-BR/1.1.0/), e este projeto adere ao [Versionamento Semântico](https://semver.org/lang/pt-BR/).

---

## [1.12.0] - 2026-12-13

### Corrigido
- **Tela cheia no Android (correção definitiva)**: ao tocar em tela cheia, o vídeo agora **gira automaticamente para paisagem** e **esconde a barra de status, a barra de navegação do Android e a barra inferior/superior do app**, ficando só o vídeo.
  - Causa raiz: o WebView do Tauri/wry encerra na hora qualquer `requestFullscreen()` e não suporta `screen.orientation.lock()`, por isso as tentativas anteriores via JavaScript não funcionavam.
  - Solução: ponte nativa em Kotlin (`MainActivity.kt` → `window.CkourseNative`) que força paisagem (gira para os dois lados), ativa o modo imersivo (as barras só aparecem com um deslize e somem de novo), ocupa a área do notch e mantém a tela ligada durante o vídeo.
  - O botão/gesto **voltar** sai da tela cheia (antes saía da página).
  - O modo imersivo é reaplicado ao voltar de notificações, diálogos ou de outro app.
  - Corrigido um `transform` residual da animação de entrada da página do curso que impedia o player de cobrir a tela inteira.
- **Desktop**: o botão de tela cheia da janela (barra superior) não faz mais o player entrar em modo "tela cheia" por engano.
- **Player**: os botões de avançar/voltar respeitam a configuração de segundos de pulo alterada durante a reprodução (antes ficavam com o valor antigo).
- **Smart Merge apagava progresso entre dispositivos**: trocar de aula atualizava o `updated_at` de **todas** as aulas do curso, fazendo com que, no merge, elas sobrescrevessem aulas concluídas/posições mais recentes de outro dispositivo. Agora só as aulas que realmente mudam são atualizadas.
- **Backup podia subir banco corrompido**: o upload lia o arquivo `.db` direto do disco depois de liberar o lock (podia pegar uma escrita no meio). Agora usa um snapshot consistente (`VACUUM INTO`).
- **Um dispositivo sobrescrevia o progresso do outro na nuvem**: o backup enviava o banco local sem olhar se outro aparelho tinha enviado algo depois. Agora o fluxo é *pull → merge → push*: se a nuvem mudou desde o último sincronismo, mescla antes de enviar.
- **`gdrive_last_sync_time` nunca era gravado**, o que fazia o app baixar e mesclar o banco inteiro a cada abertura. Agora é registrado após cada envio/restauração.
- Várias alterações (editar curso, resetar progresso, importar, excluir, duração das aulas) não agendavam o envio para a nuvem.

### Adicionado
- **Persistência à prova de perda de dados**:
  - A posição do vídeo é salva a cada 10s durante a reprodução e imediatamente quando o app vai para segundo plano. Antes era salva só no pause/troca de aula, então o Android matar o app no meio do vídeo perdia o progresso.
  - Alterações pendentes de envio ficam marcadas em disco (`localStorage`) e são enviadas na hora quando o app vai para segundo plano/minimiza, ou na próxima abertura caso o app tenha sido fechado/morto ou estivesse sem internet.
  - O banco baixado da nuvem é validado (`PRAGMA quick_check`) e o merge é **atômico** (transação: aplica tudo ou nada). Se a cópia da nuvem estiver corrompida, a cópia local boa a substitui.
  - Backup, restauração e merge nunca rodam em paralelo (lock global no backend).
- **Girar o celular para paisagem com o vídeo tocando entra em tela cheia automaticamente** (como no YouTube).
- **CI de validação** (`.github/workflows/ci.yml`): todo push em branch de trabalho e PR roda typecheck/build do frontend, `cargo check` e build do APK Android (disponível como artifact), antes de chegar na `main`.
- Barra de navegação inferior do mobile respeita a área de gestos do Android (`safe-area-inset-bottom`).

### Alterado
- Indicador "Sincronizando nuvem..." traduzido (i18n) e exibido só quando há sincronismo de fato.
- Removido do repositório um APK antigo gerado localmente (`Ckourse-Mobile-Galaxy.apk`). O APK oficial é sempre o anexado na release do GitHub. `*.apk` e `*.aab` adicionados ao `.gitignore`.

---

## [1.11.0] - 2026-07-12

### Adicionado
- **Proxy TCP Nativo de Vídeo (Mobile/Desktop)**: Reescrevemos o mecanismo de interceptação de vídeo para usar um servidor HTTP TCP puro em Rust (127.0.0.1) ao invés do protocolo `asset://` do Tauri. Isso remove qualquer dependência do motor de rede falho da WebView do Android (`WebResourceResponse`), permitindo que o ExoPlayer gerencie os requests (Range) perfeitamente de forma nativa e burlando de vez os crashes e engasgos.
- O carregamento de vídeos direto da nuvem não exige mais o download total (bloqueante) do arquivo no Mobile.

### Corrigido
- Bugs de Typescript não permitindo compilar após a remoção de variáveis obsoletas de vídeo (como `cacheDriveVideo`).
- Build do Github Actions da versão Android configurada para forçar tag de releases limpas.

---

## [1.10.19] - 2026-07-09

### Adicionado
- **Compatibilidade Mobile Completa (Android)**: App totalmente responsivo (AppShell, Dashboard e CourseDetail).
- **Build Automático do APK**: Adicionada rotina de CI/CD no GitHub Actions para geração e atualização autônoma do app no Android.
- **Sincronismo Inteligente (Smart Sync)**: Novo modelo *offline-first* via Google Drive. Utiliza de *merge* SQL (`ATTACH DATABASE`) garantindo que o progresso nunca seja sobrescrito incorretamente entre dispositivos.
- Configuração das credenciais nativas padrão do Google Drive, dispensando chaves manuais em todas as instalações.

### Corrigido
- **Streaming de Vídeos do Google Drive (Mobile/Desktop)**: 
  - Correção total das falhas de reprodução no Android WebView. 
  - Implementação de um buffer em memória condicional (150 MB no Android vs 5 MB no Desktop) para desviar dos bugs do `MediaPlayer` nativo em cursos grandes.
  - Substituição inteligente do código de status `206 Partial Content` por `200 OK` quando necessário na ausência de headers `Range`.
  - Injeção forçada do formato `Content-Type: video/mp4` para as respostas do proxy não serem rejeitadas no mobile.
  - Suporte ao formato de requests `bytes=-N` (range invertido).
- **Tratamento de Fechamento**: Prevenção de loop ou crash na saída do app devido ao atraso da rotina de salvamento do Smart Sync.
- **Ambiente de Build**: Correções em paths absolutos do NodeJS no Android e reparos nos imports do `tauri-plugin-opener`.
- **Restauração de Dados**: Corrigido bug de concorrência (`MutexGuard`) e ambiguidade de colunas SQL durantes os testes de restauração de banco do Google Drive.

## [1.9.0] - 2026-07-08

### Adicionado
- **Backup Automático (Google Drive)**: Sistema de backup inteligente e invisível que sobe seu banco de dados para a nuvem a cada 15 minutos de forma assíncrona, garantindo a segurança dos dados sem travar a interface.
- **Restauração Segura**: Refatoração completa da rotina de restauração. Agora o aplicativo realiza um *checkpoint* no cache WAL do banco de dados e cria um backup de segurança local (`ckourse_safety_backup.db`) automaticamente ANTES de qualquer restauração da nuvem.
- **SQLite Backup API Nativa**: Troca da sobrescrita manual de arquivos do banco de dados (que causava corrupção de sessões e perda de tokens) para o uso da API oficial de Backup do SQLite embarcada na compilação do backend Rust.
- Atualização sem necessidade de reinício: A restauração da nuvem aplica as mudanças dinamicamente sem exigir a reinicialização forçada do aplicativo.

---

## [1.8.8] - 2026-07-08

### Corrigido
- Removido import inativo de `invoke` no TypeScript que impedia a compilação.

---

## [1.8.7] - 2026-07-08

### Adicionado
- **Proxy Nativo GDrive (`gdrive://`)**: Todo o tráfego de vídeo do Google Drive agora passa pelo backend Rust via `reqwest` autenticado. Isso burla o limite de requisições "anti-bot/DDoS" do Google, que bloqueava a tag `<video>` do navegador e impedia a reprodução de mídias muito longas ou com muitos pulos.

---

## [1.8.6] - 2026-07-08

### Corrigido
- **Bypass de verificação de vírus**: Inserção nativa da flag `&acknowledgeAbuse=true` na API do Google Drive para impedir que vídeos maiores que 100MB retornem HTML de alerta ao invés dos bytes do vídeo.

---

## [1.8.5] - 2026-07-08

### Corrigido
- Correção crítica no parser do Drive API (`error decoding response body`) ao importar pastas usando apenas a flag `fields=name`.
- Adicionado Indicador Visual de Conexão no menu de Configurações (com status dinâmico via React state).

---

## [1.8.4] - 2026-07-08

### Adicionado
- **Integração NATIVA Google Drive via OAuth2**: Agora é possível conectar sua conta do Google e importar pastas do Drive diretamente.
- O Ckourse roda um mini servidor TCP no Rust (porta 3456) para capturar o callback de OAuth offline.
- Reprodução de vídeos direto da nuvem via streaming HTTPS da API `alt=media`.

---

## [1.5.3] - 2026-06-15

### Corrigido
- **yt-dlp**: captura stderr em thread separada para evitar deadlock e mostrar erro real ao usuário
- **yt-dlp**: formato de vídeo com fallback mais robusto (`bv*[ext=mp4]+ba[ext=m4a]/b[ext=mp4]/bv*+ba/b`)
- **yt-dlp**: adicionado `--no-colors` para output limpo no parsing
- Mensagem de erro agora mostra a última linha do stderr do yt-dlp (ex: problema de rede, URL inválida, falta de ffmpeg)

---

## [1.5.2] - 2026-06-15

### Adicionado
- **Indicador visual de progresso do download YouTube**: card animado com barra de progresso, título do vídeo sendo baixado e contagem X/Y
- Backend: yt-dlp roda com `spawn()` + streaming de stdout (não bloqueia a UI)
- Backend: emite eventos Tauri `ytdlp-progress` em tempo real
- Frontend: escuta eventos via `listen("ytdlp-progress")` e atualiza UI com animação

---

## [1.5.1] - 2026-06-15

### Adicionado
- **Importação do YouTube**: tab "YouTube" na página de importação com campo de URL, validação de yt-dlp, seleção de pasta destino e download automático
- **Visualizador de PDF inline**: clique em recurso PDF abre viewer fullscreen dentro do app (sem abrir externamente)
- **Tags customizadas UI**: input de tags no painel de edição de curso com add/remove e persistência

---

## [1.5.0] - 2026-06-15

### Adicionado
- **Export/Import banco de dados**: botões "Exportar banco" e "Importar banco" nas Configurações. Cria backup automático ao importar.
- **Sistema de tags**: tabela `course_tags` (many-to-many) com comandos `get_course_tags`, `set_course_tags`, `get_all_tags`
- **Modo foco**: botão 👁 no header do CourseDetail — esconde header e sidebar do currículo com animação
- **Backend YouTube (yt-dlp)**: comandos `check_ytdlp` e `download_youtube_playlist` — baixa playlist como MP4 + legendas VTT
- Migration automática para tabela `course_tags` com índices

---

## [1.4.0] - 2026-06-15

### Adicionado
- **Atalhos N/P**: tecla N para próxima aula, Shift+P para aula anterior no player
- **Exportar notas como Markdown**: botão "Markdown" na página Notas — converte HTML para Markdown com timestamps preservados
- **Indicador de tempo restante**: cards do dashboard mostram "~2h30" restantes por curso
- **Filtro por status na sidebar**: links rápidos "Em Progresso", "Não Iniciado", "Concluído"
- **Tooltip de progresso**: hover no card mostra "15/20 aulas • ~2h restantes"
- **Copiar nota**: botão de copy no hover de cada nota (copia texto limpo pro clipboard)
- **Velocidade salva por curso**: persiste no SQLite via settings (`speed_course_{id}`), restaurada ao reabrir

### Alterado
- Struct `Course` agora inclui `total_duration` (soma das durações de todas as aulas)
- Query `get_all_courses` e `get_bookmarked_courses` retornam duração total
- VideoPlayer aceita prop `onPrevious` e `onSpeedChange`

---

## [1.3.2] - 2026-06-15

### Adicionado
- Tradução completa de strings restantes: NoteEditor, VideoPlayer tooltips, SidebarSearch, AppShell
- Chaves i18n: `noResultsFor`, `currentTime`, `goToTime`, `bold`, `italic`, `underline`, `strikethrough`, `typeAtToTag`, `writeANote`, tooltips do player, `navigation`, `app`, `anotherLesson`

---

## [1.3.0] - 2026-06-15

### Adicionado
- **Cobertura completa de i18n para pt-BR**: ~80 novas chaves de tradução
- Traduzidos: Settings, CourseDetail, ImportCourse, Progress, Notes, Bookmarks
- Traduzidos: CourseEditPanel, VideoPlayer, UpdateBanner, DashboardStats, CourseCard
- Traduzidos: CourseCelebration, NotesPanel, SectionAccordion
- Toasts de erro, badges de status, labels de nível e datas agora usam i18n

---

## [1.2.1] - 2026-06-09

### Corrigido
- Variável não utilizada (`sortLabels`) que impedia a compilação do TypeScript

---

## [1.2.0] - 2026-06-09

### Adicionado
- **Escolher local do banco de dados**: botão nas Configurações → Biblioteca para selecionar uma pasta customizada
- **Restaurar padrão**: botão para voltar o banco ao local padrão (AppData)

### Melhorado
- Módulo portátil suporta 3 modos: padrão, `.portable`, e pasta customizada

---

## [1.1.0] - 2026-06-09

### Adicionado
- **Modo Portátil**: arquivo `.portable` ao lado do executável ativa modo portátil
- **i18n**: sistema de tradução com suporte a pt-BR e English
- **Seletor de idioma** nas Configurações
- **CI/CD automático**: cada push na main gera release
- AGENTS.md, ROADMAP.md, CHANGELOG.md

---

## [1.0.5] - 2026-06-09

### Adicionado
- Primeiro build do fork com CI próprio
- Atribuição ao autor original

---

## [1.0.4] - Base original

Release original do projeto [Ckourse](https://github.com/redaantar/ckourse) por Reda Antar.
