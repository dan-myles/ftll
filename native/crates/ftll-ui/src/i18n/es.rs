//! Spanish interface copy. Keys are English UI literals, never model output or identifiers.

pub(crate) fn lookup(en: &str) -> Option<&'static str> {
    Some(match en {
        "Add model" => "Añadir modelo",
        "Local server" => "Servidor local",
        "1 model" => "1 modelo",
        "Thinking" => "Pensando",
        "Calling a tool" => "Usando una herramienta",
        // Construct (C1)
        "Clear" => "Borrar",
        "Read full brief" => "Leer el resumen completo",
        "Reported" => "Avisos",
        "Open project" => "Abrir proyecto",
        "Since you left" => "Desde que te fuiste",
        "Review request" => "Revisar solicitud",
        "Show overview" => "Mostrar resumen",
        "Hide overview" => "Ocultar resumen",
        "Add memory" => "Añadir recuerdo",
        "Filter" => "Filtrar",
        "Filter activity" => "Filtrar actividad",
        "Construct" => "Constructo",
        "Open Construct before pausing it." => "Abre el constructo antes de pausarlo.",
        "Resume Construct to send your draft." => "Reanuda el constructo para enviar el borrador.",
        "Message your construct" => "Escribe a tu constructo",
        "Needs your call" => "Requiere tu decisión",
        "Review decision" => "Revisar decisión",
        "Only you can change these instructions. Promote adds this text. Dismiss leaves them as they are." => {
            "Solo tú puedes cambiar estas instrucciones. Incorporar añade el texto. Descartar las deja como están."
        }
        "Promote" => "Incorporar",
        "Open Construct" => "Abrir el constructo",
        "Ask Construct to start one" => "Pedirle al constructo que inicie uno",
        "Overview" => "Resumen",
        "Pause Construct" => "Pausar el constructo",
        "Pause your construct" => "Pausa tu constructo",
        "Pause for one hour" => "Pausar una hora",
        "Pause until tomorrow" => "Pausar hasta mañana",
        "For one hour" => "Durante una hora",
        "Until tomorrow at 9 AM" => "Hasta mañana a las 9",
        "Until I resume" => "Hasta que lo reanude",
        "Your construct won’t start new work. It will ask its running threads to stop." => {
            "Tu constructo no iniciará más trabajo. Pedirá a los hilos en curso que se detengan."
        }
        "Your construct won’t start new work while paused. Active threads will keep running." => {
            "Tu constructo no iniciará más trabajo durante la pausa. Los hilos en curso seguirán en marcha."
        }
        "Stop running work" => "Detener el trabajo en curso",
        "No captain host is online." => "No hay equipos para capitanes en línea.",
        "Construct couldn’t open." => "No se pudo abrir el constructo.",
        "Opening Construct…" => "Abriendo el constructo…",
        "Activity" => "Actividad",
        "Ideas routed" => "Ideas asignadas",
        "Asked where to send an idea" => "Se preguntó dónde enviar una idea",
        "Recorded your choice" => "Se guardó tu decisión",
        "Withdrew an idea" => "Se retiró una idea",
        "Needs you" => "Te necesita",
        "Open issues" => "Incidencias abiertas",
        "Fleet health" => "Estado de los equipos",
        "All machines reachable" => "Todos los equipos disponibles",
        "Daily budget" => "Presupuesto diario",
        "Standing orders" => "Instrucciones permanentes",
        "About you" => "Sobre ti",
        "Nothing saved yet." => "Aún no hay nada guardado.",
        "No activity yet." => "Aún no hay actividad.",
        "Sent a notice" => "Aviso enviado",
        "Started a thread" => "Hilo iniciado",
        "Started an errand" => "Encargo iniciado",
        "Paused Construct" => "Constructo en pausa",
        "Resumed Construct" => "Constructo reanudado",
        // Repos, not folders (G1)
        "Add a repo…" => "Añadir un repositorio…",
        "Add repo" => "Añadir repositorio",
        "Add another" => "Añadir otro",
        "Adding a repo" => "Añadiendo un repositorio",
        "Cloning the repo" => "Clonando el repositorio",
        "In the checkout" => "En la copia de trabajo",
        "Checkout" => "Copia de trabajo",
        "Paste a repository's address, such as https://github.com/owner/name, or type owner/name" => {
            "Pega la dirección de un repositorio, como https://github.com/owner/name, o escribe owner/name"
        }
        "A project is a git repository. Add one by its address, and threads on any machine you connect can work in it." => {
            "Un proyecto es un repositorio git. Añádelo por su dirección y los hilos de cualquier equipo que conectes podrán trabajar en él."
        }
        "Each thread works in its own worktree beside the checkout, so the checkout is never touched." => {
            "Cada hilo trabaja en su propio worktree junto a la copia de trabajo, que nunca se toca."
        }
        "Threads work in the checkout itself, on whatever is checked out." => {
            "Los hilos trabajan en la propia copia de trabajo, sobre lo que esté activo."
        }
        "Loading GitHub repositories…" => "Cargando repositorios de GitHub…",
        "No GitHub repositories found. Paste a repository address." => {
            "No se encontraron repositorios de GitHub. Pega la dirección de un repositorio."
        }
        "The construct keeps a copy, and any machine can run it." => {
            "El constructo guarda una copia y cualquier equipo puede usarlo."
        }
        "Add a repo, then start a swarm for it here or from its menu." => {
            "Añade un repositorio e inicia un enjambre aquí o desde su menú."
        }
        // Auto-updates (U7)
        "Updates" => "Actualizaciones",
        "New FTLL releases from GitHub, for the construct and every machine with it." => {
            "Nuevas versiones de FTLL desde GitHub, para el constructo y todos sus equipos."
        }
        "Releases" => "Versiones",
        "Channel" => "Canal",
        "Stable: tested releases. Nightly: a build of main each night it changed, and stable releases once they pass it." => {
            "Estable: versiones probadas. Nightly: una compilación de main cada noche que cambió, y las estables cuando la superan."
        }
        "Stable" => "Estable",
        "Update automatically" => "Actualizar automáticamente",
        "The construct looks every 6 hours, downloads and checks a new release, and puts it in place. Machines follow." => {
            "El constructo busca cada 6 horas, descarga y verifica una versión nueva y la instala. Los equipos la siguen."
        }
        "Apply" => "Instalar",
        "Updates never interrupt a running turn. They wait for every turn to end, and with At night, for 3:00 too." => {
            "Las actualizaciones nunca interrumpen un turno. Esperan a que terminen todos y, con De noche, también a las 3:00."
        }
        "Once nothing runs" => "Cuando nada se ejecute",
        "At night" => "De noche",
        "This construct" => "Este constructo",
        "Check now" => "Comprobar ahora",
        "Update now" => "Actualizar ahora",
        "Downloading" => "Descargando",
        "Waiting for turns" => "Esperando turnos",
        "Didn't update" => "No se actualizó",
        "Up to date" => "Al día",
        "Follows the construct" => "Sigue al constructo",
        "This release has no notes." => "Esta versión no tiene notas.",
        // Build hosts and device mirrors (F1)
        "Stream interrupted" => "Transmisión interrumpida",
        "Setting Simlock up…" => "Configurando Simlock…",
        // Swarms on the rail (B1)
        "Add a repo" => "Añadir un repositorio",
        "Repo" => "Repositorio",
        "1 batch running" => "1 lote en marcha",
        "A swarm works in a repo. Add one to start." => {
            "Un enjambre trabaja en un repositorio. Añade uno para empezar."
        }
        "A swarm is a long-running orchestrator that plans work and hands it to threads across your machines." => {
            "Un enjambre es un orquestador de larga duración que planifica el trabajo y lo reparte en hilos por tus equipos."
        }
        "A batch runs one brief over many items at once, a thread for each." => {
            "Un lote aplica un mismo encargo a muchos elementos a la vez, con un hilo para cada uno."
        }
        // Worker tools (B1.6)
        "Worker tools" => "Herramientas de los equipos",
        "What agents get on each machine. A tool’s switch at the top is the default for every machine; a cell sets one machine its own way." => {
            "Lo que reciben los agentes en cada equipo. El interruptor de arriba es el valor por defecto para todos; una celda ajusta un equipo por su cuenta."
        }
        "What agents get on each machine. A tool's switch at the top is the default for every machine; a cell sets one machine its own way." => {
            "Lo que reciben los agentes en cada equipo. El interruptor de arriba es el valor por defecto para todos; una celda ajusta un equipo por su cuenta."
        }
        "Roles and tools" => "Funciones y herramientas",
        "Needs Xcode or Android SDK" => "Necesita Xcode o el SDK de Android",
        "Needs Apple silicon or x86_64" => "Necesita Apple silicon o x86_64",
        "Not enough disk" => "No hay disco suficiente",
        "Set here" => "Ajustado aquí",
        "Use default" => "Usar el valor por defecto",
        "Installing…" => "Instalando…",
        "Didn't install" => "No se instaló",
        "Not on this machine" => "No en este equipo",
        "No machines yet. Pair one on the Machines screen." => {
            "Aún no hay equipos. Empareja uno en la pantalla Equipos."
        }
        "Waiting for the construct's settings…" => "Esperando los ajustes del constructo…",
        // Baku (B1)
        "3D" => "3D",
        "Drag to orbit" => "Arrastra para girar",
        "No 3D scene" => "No hay escena 3D",
        "The agent builds a scene with ftll_3d when it models something. You watch it here as it goes." => {
            "El agente crea una escena con ftll_3d cuando modela algo. Aquí la ves mientras avanza."
        }
        "Reconnecting…" => "Reconectando…",
        "The agent is editing" => "El agente está editando",
        "The agent is rendering" => "El agente está renderizando",
        "The 3D scene. Drag to turn it." => "La escena 3D. Arrastra para girarla.",
        "No frame" => "Sin imagen",
        "Rendering the first frame…" => "Renderizando la primera imagen…",
        " (an earlier take)" => " (una toma anterior)",
        "Earlier take" => "Toma anterior",
        "Later take" => "Toma siguiente",
        "3D with Baku" => "3D con Baku",
        "Installing Baku…" => "Instalando Baku…",
        "scenes" => "escenas",
        "Agents on each Mac and Linux machine build and render 3D models with ftll_3d, through Baku, a headless Blender FTLL installs (about 780 MB)." => {
            "Los agentes de cada Mac y equipo Linux crean y renderizan modelos 3D con ftll_3d, mediante Baku, un Blender sin interfaz que FTLL instala (unos 780 MB)."
        }
        "3D scenes at once" => "Escenas 3D a la vez",
        "How many 3D scenes this machine holds open at the same time, each about half a gigabyte." => {
            "Cuántas escenas 3D mantiene abiertas este equipo a la vez, cada una de medio gigabyte."
        }
        "Set up Simlock" => "Configurar Simlock",
        "Set up Simlock…" => "Configurar Simlock…",
        "Agents can lease iOS simulators and Android emulators here through Simlock." => {
            "Los agentes pueden usar aquí simuladores de iOS y emuladores de Android mediante Simlock."
        }
        "Agents on any machine can run builds here with ftll_build." => {
            "Los agentes de cualquier equipo pueden compilar aquí con ftll_build."
        }
        "Build host" => "Equipo de compilación",
        "Threads at once" => "Hilos a la vez",
        "Extra threads wait for a free slot. Lowering the limit lets running threads finish." => {
            "Los demás hilos esperan un espacio libre. Si reduces el límite, los hilos activos pueden terminar."
        }
        "waiting for a slot" => "en espera de un espacio",
        "Builds at once" => "Compilaciones a la vez",
        "Device host" => "Equipo de dispositivos",
        "Extra labels builds and leases can ask for, such as gpu or fast, separated by spaces." => {
            "Etiquetas adicionales que pueden pedir las compilaciones y los dispositivos, como gpu o fast, separadas por espacios."
        }
        "Fleet roles" => "Funciones en la flota",
        "How many builds this machine runs at the same time." => {
            "Cuántas compilaciones ejecuta este equipo a la vez."
        }
        "builds" => "compilaciones",
        "build" => "compilación",
        "backup" => "copia de seguridad",
        "minute" => "minuto",
        "Builds" => "Compilaciones",
        "Devices" => "Dispositivos",
        "Runs threads" => "Ejecuta hilos",
        "Off: a build machine" => "Desactivado: máquina de compilación",
        "Takes nothing new while its work finishes" => "No acepta nada nuevo mientras termina su trabajo",
        "New threads can run here. A build and simulator machine turns this off; its threads stay where they are." => {
            "Aquí pueden ejecutarse hilos nuevos. Una máquina de compilación y simuladores lo desactiva; sus hilos siguen donde están."
        }
        "Draining" => "Vaciando",
        "No new threads, builds or devices go here. What is running finishes." => {
            "Aquí no van hilos, compilaciones ni dispositivos nuevos. Lo que se ejecuta termina."
        }
        "Build & simulator" => "Compilación y simuladores",
        "Custom" => "Personalizado",
        "3D previews" => "Vistas previas 3D",
        "Runs agents' threads. Its builds and simulators go to a build and simulator machine when one is online." => {
            "Ejecuta los hilos de los agentes. Sus compilaciones y simuladores van a una máquina de compilación y simuladores cuando hay una en línea."
        }
        "Runs no threads. Takes builds, and devices where Xcode or the Android SDK is found." => {
            "No ejecuta hilos. Acepta compilaciones, y dispositivos donde haya Xcode o el SDK de Android."
        }
        "Starts with the roles switched on below. Devices turn on only where Xcode or the Android SDK is found." => {
            "Empieza con los roles activados abajo. Los dispositivos solo se activan donde haya Xcode o el SDK de Android."
        }
        "No builds yet" => "Aún no hay compilaciones",
        "No device hosts" => "No hay equipos de dispositivos",
        "Leased" => "Asignados",
        "Hosts" => "Equipos",
        "Release" => "Liberar",
        "All devices" => "Todos los dispositivos",
        "1 artifact" => "1 artefacto",
        "Rotate" => "Girar",
        "Lock" => "Bloquear",
        "Home" => "Inicio",
        "No device" => "Sin dispositivo",
        "Opening the screen…" => "Abriendo la pantalla…",
        "Sending the code" => "Enviando el código",
        "Succeeded" => "Correcta",
        "Lost with its host" => "Perdida con su equipo",
        "No devices leased. Agents lease one with ftll_device." => {
            "No hay dispositivos asignados. Los agentes piden uno con ftll_device."
        }
        "Agents run builds on build hosts with ftll_build. Turn on Builds for a machine on its tile." => {
            "Los agentes compilan en equipos de compilación con ftll_build. Activa Compilaciones en la tarjeta de un equipo."
        }
        "A Mac with Xcode or a machine with the Android SDK can host simulators through Simlock. Turn on Devices on its tile." => {
            "Un Mac con Xcode o un equipo con el SDK de Android puede alojar simuladores mediante Simlock. Activa Dispositivos en su tarjeta."
        }
        "The agent leases a simulator or emulator with ftll_device when it needs one." => {
            "El agente pide un simulador o emulador con ftll_device cuando lo necesita."
        }
        "Queue your message for up to 24 hours." => "Puedes dejar tu mensaje en cola hasta 24 horas.",
        "Queue message" => "Poner mensaje en cola",
        "This folder is no longer available." => "Esta carpeta ya no está disponible.",
        "Move this thread to a project with a working checkout." => {
            "Mueve este hilo a un proyecto con una copia de trabajo disponible."
        }
        "Archive the project to hide it from the sidebar. Its threads are kept." => {
            "Archiva el proyecto para ocultarlo de la barra lateral. Se conservan sus hilos."
        }
        "Show source" => "Mostrar código fuente",
        "Preview unavailable" => "Vista previa no disponible",
        "View source" => "Ver código fuente",
        "Copy image" => "Copiar imagen",
        "Couldn't copy the image." => "No se pudo copiar la imagen.",
        "Hide source" => "Ocultar código fuente",
        "Ask the orchestrator to turn your goal into tasks." => {
            "Pide al orquestador que divida tu objetivo en tareas."
        }
        "Ask an agent to publish a plan or report in the chat." => {
            "Pide a un agente que publique un plan o informe en el chat."
        }
        "Loading accounts…" => "Cargando cuentas…",
        "Couldn’t load accounts" => "No se pudieron cargar las cuentas",
        "Couldn’t load artifacts" => "No se pudieron cargar los artefactos",
        "Couldn’t load this thread" => "No se pudo cargar este hilo",
        "Can’t read this folder" => "No se puede leer esta carpeta",
        "No files here" => "No hay archivos aquí",
        "This folder is empty." => "Esta carpeta está vacía.",
        "Go up one level" => "Subir un nivel",
        "Loading files…" => "Cargando archivos…",
        "Loading issues…" => "Cargando incidencias…",
        "No matching projects" => "No hay proyectos que coincidan",
        "A layout holds up to eight repositories." => "El límite es de ocho repositorios por estructura.",
        "Repositories" => "Repositorios",
        "Project layout" => "Estructura del proyecto",
        "New threads get a private worktree for each repository. Existing threads keep their folders." => {
            "Cada hilo nuevo tendrá un árbol de trabajo privado por repositorio. Los hilos existentes conservarán sus carpetas."
        }
        "This project" => "Este proyecto",
        "Find a project" => "Buscar un proyecto",
        "Add repository" => "Añadir repositorio",
        "Set up layout" => "Configurar estructura",
        "Save layout" => "Guardar estructura",
        "Edit layout" => "Editar estructura",
        "Choose a project above to group repositories in new threads." => {
            "Elige un proyecto arriba para agrupar repositorios en los hilos nuevos."
        }
        "Add another project on the same machine first." => "Primero añade otro proyecto en el mismo equipo.",
        "Settings changed. Cancel and reopen the layout." => {
            "Los ajustes cambiaron. Cancela y vuelve a abrir la estructura."
        }
        "Repository folders cannot overlap" => "Las carpetas de los repositorios no pueden solaparse",
        "Choose between two and eight repositories" => "Elige entre dos y ocho repositorios",
        "Use relative folders like apps/shop with letters, digits, dots, dashes or underscores" => {
            "Usa rutas relativas como apps/shop con letras, números, puntos, guiones o guiones bajos"
        }
        " Then the conversation goes back to before this message, and its text returns to the field." => {
            " La conversación volverá al punto anterior a este mensaje y podrás volver a editarlo."
        }
        " Your current versions are saved; you can undo this." => {
            " Se guardarán tus versiones actuales para poder deshacer el cambio."
        }
        " and " => " y ",
        " · canceled" => " · cancelado",
        " · draft" => " · borrador",
        ", active here" => ", activa aquí",
        ", active there" => ", activa allí",
        ", and " => ", y ",
        ", cut off: the machine's link dropped" => ", se perdió la conexión con el equipo",
        ", searched for 10 s and stopped" => ", la búsqueda se detuvo a los 10 s",
        ", the first ones only" => ", solo las primeras",
        "1 call" => "1 llamada",
        "1 earlier tool call" => "1 llamada anterior",
        "1 edit" => "1 cambio",
        "1 entry read" => "1 entrada leída",
        "1 line" => "1 línea",
        "1 run going" => "1 ejecución activa",
        "1 setting" => "1 ajuste",
        "1 thread" => "1 hilo",
        "1 update from your swarms" => "1 novedad de tus enjambres",
        "1Password reference" => "Referencia de 1Password",
        "2h, tomorrow 9am, friday 17:00" => "2h, mañana 9am, viernes 17:00",
        "A code block in " => "Un bloque de código en ",
        "A code block." => "Un bloque de código.",
        "A git action is running." => "Hay una operación de Git en curso.",
        "A large diff is on its way." => "Cargando un conjunto grande de cambios.",
        "A picture behind the sidebar, printed in colour dots and fading out." => {
            "Imagen de puntos de color que se difumina tras la barra lateral."
        }
        "A project's value wins over its machine's, which wins over everywhere's. Each setting says where its value comes from." => {
            "Los ajustes de proyecto prevalecen sobre los del equipo, y estos sobre los globales. Cada ajuste indica el origen de su valor."
        }
        "A pull request changes" => "Cambia una solicitud de cambio",
        "A question" => "Una pregunta",
        "A terminal opens in this thread's folder, on its machine." => {
            "El terminal se abre en la carpeta y el equipo de este hilo."
        }
        "A thread ends" => "Termina un hilo",
        "A thread whose pull request merges moves to Settled, unless its agent watches the pull request or it is pinned, snoozed or running." => {
            "Al integrar una solicitud, el hilo pasa a Resueltos salvo que el agente la supervise o el hilo esté fijado, pospuesto o en ejecución."
        }
        "A thread's pull request opening, merging, closing, or its checks or review changing." => {
            "Al abrir, integrar o cerrar la solicitud de cambio de un hilo, o cuando cambien sus comprobaciones o su revisión."
        }
        "A thread's workspace is set once it has messages. Start a new thread to work elsewhere." => {
            "El espacio de trabajo queda fijado con el primer mensaje. Inicia otro hilo para cambiarlo."
        }
        "API key" => "Clave de API",
        "About FTLL" => "Acerca de FTLL",
        "About" => "Acerca de",
        "Account limits" => "Límites de cuenta",
        "Accounts show once it answers." => "Las cuentas aparecerán cuando responda.",
        "Accounts" => "Cuentas",
        "Active" => "Activo",
        "Add a comment" => "Añadir un comentario",
        "Add a label" => "Añadir etiqueta",
        "Add a machine over SSH" => "Añadir un equipo por SSH",
        "Add a machine" => "Añadir un equipo",
        "Add a project before opening a prompt link." => {
            "Añade un proyecto antes de abrir un enlace de mensaje."
        }
        "Add a project first: an automation belongs to one." => {
            "Primero añade un proyecto para la automatización."
        }
        "Add a project folder" => "Añadir carpeta de proyecto",
        "Add a project folder, then start a swarm for it here or from its menu." => {
            "Añade una carpeta de proyecto e inicia un enjambre aquí o desde su menú."
        }
        "Add a project from the sidebar whenever you're ready." => {
            "Añade un proyecto desde la barra lateral cuando quieras."
        }
        "Add a project to see its pull requests." => "Añade un proyecto para ver sus solicitudes de cambio.",
        "Add a provider" => "Añadir proveedor",
        "Add a server" => "Añadir servidor",
        "Add account" => "Añadir cuenta",
        "Add an account for one below. OpenCode's own free models need no account." => {
            "Añade una cuenta abajo. Los modelos gratuitos de OpenCode no necesitan cuenta."
        }
        "Add an account" => "Añadir una cuenta",
        "Add another machine" => "Añadir otro equipo",
        "Add another project on this machine to move the conversation there." => {
            "Añade otro proyecto en este equipo para mover allí la conversación."
        }
        "Add comment" => "Añadir comentario",
        "Add endpoint" => "Añadir servidor",
        "Add key" => "Añadir clave",
        "Add machine" => "Añadir equipo",
        "Add one with the command that runs it or its address." => {
            "Añade uno con el comando que lo inicia o su dirección."
        }
        "Add over SSH" => "Añadir por SSH",
        "Add project" => "Añadir proyecto",
        "Add the selection to the chat" => "Añadir la selección al chat",
        "Add to Executor" => "Añadir a Executor",
        "Add to group" => "Añadir a un grupo",
        "Add to group…" => "Añadir a un grupo…",
        "Add" => "Añadir",
        "Adding one, if you want" => "Añadir un equipo opcional",
        "Adding the folder" => "Añadiendo la carpeta",
        "After a turn uses the prompt cache, OpenCode can summarize the conversation while it’s idle. This uses tokens. Set to 0 to turn it off." => {
            "Después de usar la caché del mensaje, OpenCode puede resumir la conversación inactiva. Consume tokens. Usa 0 para desactivarlo."
        }
        "After this many days in the archive, a thread's worktree goes when nothing in it is uncommitted or unpushed. Its branch stays, and the worktree comes back when you unarchive the thread or give it work. 0 never removes one." => {
            "Tras estos días en el archivo, se elimina el árbol si no hay cambios sin confirmar o subir. La rama se conserva y el árbol se recupera al desarchivar el hilo o darle trabajo. Usa 0 para conservarlo siempre."
        }
        "Agent harness" => "Motor del agente",
        "Agent running" => "Agente en ejecución",
        "Agent" => "Agente",
        "Agents" => "Agentes",
        "All activity" => "Toda la actividad",
        "All channels" => "Todos los canales",
        "All commits" => "Todos los commits",
        "All pull requests" => "Todas las solicitudes de cambio",
        "All quiet" => "Todo al día",
        "All tasks" => "Todas las tareas",
        "All tools" => "Todas las herramientas",
        "All" => "Todo",
        "Allow once" => "Permitir una vez",
        "Allow" => "Permitir",
        "Allowed once" => "Permitido una vez",
        "Allowed" => "Permitido",
        "Always allow these hooks in this project" => "Permitir siempre estos hooks en el proyecto",
        "Always allow" => "Permitir siempre",
        "Always allowed here" => "Siempre permitido aquí",
        "Always allowed in this thread" => "Siempre permitido en este hilo",
        "Always in this thread" => "Siempre en este hilo",
        "An orchestrator plans the work toward this project's goal, launches agents on your machines and wakes when they finish or need you. Its chat opens here." => {
            "Un orquestador planifica el trabajo del proyecto, inicia agentes en tus equipos y se activa cuando terminan o te necesitan. Aquí se abre su chat."
        }
        "Answered" => "Respondida",
        "Answers reach the thread or swarm that asked." => {
            "Las respuestas llegan al hilo o enjambre que las solicitó."
        }
        "Any OpenAI-compatible server: a gateway, a router or one on your network." => {
            "Cualquier servidor compatible con OpenAI, incluido uno en tu red, una pasarela o un enrutador."
        }
        "Any machine" => "Cualquier equipo",
        "Any thread of this project, on any machine. Threads this automation starts never fire it again." => {
            "Cualquier hilo de este proyecto en cualquier equipo. Los hilos iniciados por la automatización no vuelven a activarla."
        }
        "Anyone on this network with the link can read this version." => {
            "Cualquiera en esta red con el enlace puede leer esta versión."
        }
        "Anyone who can reach the construct with this link can read this version for up to 24 hours. Check for private details. FTLL scans for common secrets." => {
            "Quien tenga el enlace y acceso al constructo podrá leer esta versión durante un máximo de 24 horas. Revisa los datos privados. FTLL busca secretos habituales."
        }
        "App" => "Aplicación",
        "Appearance" => "Apariencia",
        "Appearance, how the sidebar groups threads, diff layout and where new threads start. Other devices keep their own." => {
            "Apariencia, agrupación de los hilos, vista de diferencias y ubicación de los hilos nuevos. Cada dispositivo conserva sus propios ajustes."
        }
        "Applies to this device." => "Se aplica a este dispositivo.",
        "Approval required" => "Aprobación necesaria",
        "Ask before changes" => "Preguntar antes de cambiar",
        "Accept edits" => "Aceptar ediciones",
        "Automatic" => "Automático",
        "Approve" => "Aprobar",
        "Approved" => "Aprobada",
        "Approving" => "Aprobando",
        "Apps" => "Aplicaciones",
        "Archive project" => "Archivar proyecto",
        "Archive thread" => "Archivar hilo",
        "Archive" => "Archivar",
        "Archived" => "Archivado",
        "Artifacts" => "Artefactos",
        "Ask a question in a separate fork" => "Hacer una pregunta en una bifurcación aparte",
        "Ask anything" => "Pregunta lo que quieras",
        "Ask each agent" => "Pide a cada agente",
        "Ask for a review: a login or org/team" => {
            "Solicita una revisión con un usuario u organización/equipo"
        }
        "Ask for follow-up changes" => "Pide más cambios",
        "Ask in side chat" => "Preguntar en un chat paralelo",
        "Ask someone for a review" => "Pedir una revisión",
        "Asked" => "Preguntó",
        "Asking GitHub on this project's machine." => "Consultando GitHub en el equipo del proyecto.",
        "Asking OpenCode for its providers" => "Consultando los proveedores de OpenCode",
        "Asking the construct for a link…" => "Solicitando un enlace al constructo…",
        "Asking the construct when it fires." => "Consultando al constructo cuándo se activará.",
        "Asking the construct where it listens." => "Consultando dónde escucha el constructo.",
        "Asking the construct" => "Consultando al constructo",
        "Asking" => "Preguntando",
        "Asks before commands and file edits." => {
            "Pide permiso antes de ejecutar comandos o editar archivos."
        }
        "Assign someone" => "Asignar a alguien",
        "Assign someone: a login" => "Asignar a un usuario",
        "Assigned to me" => "Asignadas a mí",
        "Assigned" => "Asignada",
        "Assignees changed" => "Responsables actualizados",
        "Assistant" => "Asistente",
        "At a time" => "A una hora",
        "At once" => "A la vez",
        "Attach files to your answer" => "Adjuntar archivos a tu respuesta",
        "Attach files" => "Adjuntar archivos",
        "Attach to first draft" => "Adjuntar al primer borrador",
        "Attaching files needs the desktop app." => {
            "Para adjuntar archivos necesitas la aplicación de escritorio."
        }
        "Attention" => "Atención",
        "Auto" => "Automático",
        "Auto-accept edits" => "Aceptar ediciones",
        "Automations" => "Automatizaciones",
        "Away this long, the Inbox opens with what happened meanwhile." => {
            "Pasado este tiempo sin actividad, la bandeja se abre con un resumen de lo ocurrido."
        }
        "Back in the list" => "De nuevo en la lista",
        "Back to chat" => "Volver al chat",
        "Back to the files" => "Volver a los archivos",
        "Back to the swarm" => "Volver al enjambre",
        "Back to threads" => "Volver a los hilos",
        "Back up every night" => "Hacer una copia cada noche",
        "Back up now" => "Crear copia ahora",
        "Back" => "Atrás",
        "Backing up" => "Creando copia",
        "Backups" => "Copias de seguridad",
        // Issues agents file (I1)
        "Issues agents filed" => "Incidencias de los agentes",
        "filed by agents" => "de los agentes",
        "Workarounds" => "Soluciones",
        "included a workaround" => "incluyeron una solución",
        // Portable secrets (K2)
        "Secrets" => "Secretos",
        "Add secret" => "Añadir secreto",
        "Save secret" => "Guardar secreto",
        "Access" => "Acceso",
        "Save access" => "Guardar acceso",
        "Advanced" => "Avanzado",
        "Enter a valid secret name." => "Introduce un nombre de secreto válido.",
        "Enter a value." => "Introduce un valor.",
        "This name is taken. Use Replace to change its value." => {
            "El nombre ya existe. Usa Reemplazar para cambiar el valor."
        }
        "Use up to 64 letters, digits or underscores. Start with a letter or underscore." => {
            "Usa hasta 64 letras, dígitos o guiones bajos. Empieza por una letra o un guion bajo."
        }
        "Choose up to 32 entries in each group." => "Elige hasta 32 elementos por grupo.",
        "Project manager" => "Responsable del proyecto",
        "Worker" => "Agente de trabajo",
        "Shared service" => "Servicio compartido",
        "No recorded uses." => "No hay usos registrados.",
        "Recent use" => "Uso reciente",
        "Waiting for construct" => "Esperando al constructo",
        "Secret name" => "Nombre del secreto",
        "Name, e.g. DEPLOY_TOKEN" => "Nombre, p. ej. DEPLOY_TOKEN",
        "New value" => "Valor nuevo",
        "Paste the value" => "Pega el valor",
        "Paste the new value" => "Pega el valor nuevo",
        "Any agent on a paired machine can use this secret. Choose a project, machine or agent to limit access." => {
            "Cualquier agente de un equipo vinculado puede usar este secreto. Elige un proyecto, equipo o agente para limitar el acceso."
        }
        "Only the selected machines can use this secret, including their shared services." => {
            "Solo los equipos seleccionados y sus servicios compartidos pueden usar este secreto."
        }
        "Each use must match all three rows. Shared services cannot use this secret." => {
            "Cada uso debe cumplir las tres condiciones. Los servicios compartidos no pueden usar este secreto."
        }
        "This name has no active agent secret." => "No hay ningún secreto de agente activo con este nombre.",
        "Reopen this secret to check access." => "Abre el secreto de nuevo para comprobar el acceso.",
        "The construct unlocks the Vault at startup. Exports protect it with a passphrase." => {
            "El constructo abre la bóveda al arrancar. Una contraseña protege las exportaciones."
        }
        "Replace this secret to keep it in the current store." => {
            "Reemplaza este secreto para guardarlo en el almacén actual."
        }
        "Replace" => "Reemplazar",
        "Remove for good" => "Eliminar definitivamente",
        "Readable" => "Disponible",
        "Missing from the vault" => "Falta en la bóveda",
        "Kept elsewhere" => "En otro almacén",
        "Can't read" => "No se puede leer",
        "Give this construct access in your vault, then check again." => {
            "Da acceso a tu bóveda a este constructo y vuelve a comprobarlo."
        }
        "Import your sealed export or replace the missing secrets here." => {
            "Importa tu copia cifrada o reemplaza aquí los secretos que faltan."
        }
        "Replace missing values here. Copies in other stores stay there." => {
            "Reemplaza aquí los valores que faltan. Las copias de otros almacenes se conservan."
        }
        "Use FTLL Vault" => "Usar FTLL Vault",
        "Store" => "Almacén",
        "Name of a removed secret" => "Nombre de un secreto eliminado",
        "View history" => "Ver historial",
        "External vault helper" => "Programa para la bóveda externa",
        "Use a helper for provider keys in 1Password or another store. Agent secrets stay in FTLL Vault. Keep tokens out of this command." => {
            "Usa un programa para las claves de proveedores en 1Password u otro almacén. Los secretos de agentes siguen en FTLL Vault. No incluyas tokens en el comando."
        }
        "Helper command" => "Comando del programa",
        "Balanced" => "Equilibrado",
        "Base URL" => "URL base",
        "Batch" => "Lote",
        "Batches" => "Lotes",
        "Before a restore" => "Antes de restaurar",
        "Blocked first" => "Primero los bloqueados",
        "Board" => "Tablero",
        "Branch prefix" => "Prefijo de rama",
        "Branch" => "Rama",
        "Branches FTLL makes for threads." => "Ramas que FTLL crea para los hilos.",
        "Branches" => "Ramas",
        "Brief" => "Instrucciones",
        "Bring your setup" => "Importa tu configuración",
        "By model" => "Por modelo",
        "By project" => "Por proyecto",
        "By time" => "Por fecha",
        "Cache read" => "Lectura de caché",
        "Cache write" => "Escritura de caché",
        "Called" => "Llamó",
        "Calling" => "Llamando",
        "Cancel task" => "Cancelar tarea",
        "Cancel the batch" => "Cancelar el lote",
        "Cancel" => "Cancelar",
        "Cancelled" => "Cancelada",
        "Cancel…" => "Cancelar…",
        "Catch me up after" => "Mostrar resumen tras",
        "Catch-up" => "Resumen",
        "Change the order of the loaded results" => "Cambiar el orden de los resultados cargados",
        "Change" => "Cambiar",
        "Changes requested" => "Cambios solicitados",
        "Changes" => "Cambios",
        "Changing assignees" => "Cambiando responsables",
        "Changing labels" => "Cambiando etiquetas",
        "Changing where the construct listens." => "Cambiando dónde escucha el constructo.",
        "Channel ID" => "ID del canal",
        "Channels" => "Canales",
        "Chat" => "Chat",
        "Check again" => "Volver a comprobar",
        "Check out a branch to commit and push." => "Cambia a una rama para confirmar y subir cambios.",
        "Check spelling" => "Revisar ortografía",
        "Check" => "Comprobar",
        "Checked" => "Comprobado",
        "Checking OpenCode" => "Verificar OpenCode",
        "Checking link…" => "Verificando enlace…",
        "Checking this machine's GitHub sign-in…" => "Comprobando la sesión de GitHub del equipo…",
        "Checking" => "Comprobando",
        "Changed files" => "Archivos modificados",
        "Checks" => "Comprobaciones",
        "Choose a Claude Code, Codex, Pi or ACP session file" => {
            "Elige un archivo de sesión de Claude Code, Codex, Pi o ACP"
        }
        "Choose a folder to start a thread. Its agent can work on this machine or another one you connect." => {
            "Elige una carpeta para iniciar un hilo. El agente puede trabajar en este equipo o en otro que conectes."
        }
        "Choose a folder" => "Elegir carpeta",
        "Choose a machine first." => "Primero elige un equipo.",
        "Choose a model" => "Elegir modelo",
        "Choose a matching swarm in this project." => "Elige un enjambre que coincida en este proyecto.",
        "Choose one swarm at a time." => "Elige un solo enjambre a la vez.",
        "Choose a project folder" => "Elegir carpeta del proyecto",
        "Choose a provider first." => "Primero elige un proveedor.",
        "Choose an effort" => "Elegir nivel de esfuerzo",
        "Choose another" => "Elegir otra",
        "Choose at least two models" => "Elige al menos dos modelos",
        "Choose folder…" => "Elegir carpeta…",
        "Choose what to import first." => "Primero elige qué importar.",
        "Choose" => "Elegir",
        "Choosing a folder" => "Elegir carpeta",
        "Choosing how tools run" => "Elegir cómo ejecutar las herramientas",
        "Choosing the construct" => "Elegir constructo",
        "Choosing what to bring" => "Elegir qué importar",
        "Cleanup" => "Limpieza",
        "Click to close. Right-click to save or copy." => {
            "Haz clic para cerrar. Usa el botón derecho para guardar o copiar."
        }
        "The repo will appear in your sidebar when the clone finishes." => {
            "El repositorio aparecerá en la barra lateral cuando termine la clonación."
        }
        "Show progress" => "Ver progreso",
        "Clone into…" => "Clonar en…",
        "Clone into" => "Clonar en",
        "Clone a repository" => "Clonar un repositorio",
        "Clone" => "Clonar",
        "Close as done" => "Cerrar como resuelta",
        "Close it" => "Cerrar solicitud",
        "Close pull requests" => "Cerrar solicitudes de cambio",
        "Close tab" => "Cerrar pestaña",
        "Close terminal" => "Cerrar terminal",
        "Close the panel, ⌘D" => "Cerrar el panel, ⌘D",
        "Close the parity gaps with T3 Code" => "Igualar las funciones de T3 Code",
        "Close thread tab" => "Cerrar pestaña del hilo",
        "Close" => "Cerrar",
        "Closed" => "Cerrada",
        "Close…" => "Cerrar…",
        "Closing" => "Cerrando",
        "Code from the page" => "Código de la página",
        "Code" => "Código",
        "Collect every agent's final answer in one report." => {
            "Reunir las respuestas finales de los agentes en un informe."
        }
        "Command or address" => "Comando o dirección",
        "Command palette" => "Paleta de comandos",
        "Command" => "Comando",
        "Your construct" => "Tu constructo",
        "your construct" => "tu constructo",
        "Runs your construct and threads" => "Ejecuta tu constructo e hilos",
        "Construct relay" => "Relé del constructo",
        "Commands" => "Comandos",
        "Comment on the whole document" => "Comentar todo el documento",
        "Comment on these lines" => "Comentar estas líneas",
        "Comment on this change" => "Comentar este cambio",
        "Comment or review" => "Comentar o revisar",
        "Comment posted" => "Comentario publicado",
        "Comment" => "Comentar",
        "Commenting" => "Publicando comentario",
        "Comments" => "Comentarios",
        "Commit and push" => "Confirmar y subir",
        "Commit body" => "Cuerpo del commit",
        "Commit message" => "Mensaje del commit",
        "Commit subject" => "Asunto del commit",
        "Commit" => "Confirmar",
        "Commit, push and open PR" => "Confirmar, subir y abrir PR",
        "Commits" => "Commits",
        "Compact idle conversations after" => "Compactar conversaciones inactivas tras",
        "Compacting the conversation…" => "Compactando la conversación…",
        "Compaction failed" => "Error al compactar",
        "Compare phrase" => "Comparar frase",
        "Company gateway" => "Pasarela de la empresa",
        "Compare" => "Comparar",
        "Composer" => "Redactor",
        "Connect an account" => "Conectar cuenta",
        "Connect to Slack" => "Conectar con Slack",
        "Connect to a construct you already run" => "Conectarse a un constructo existente",
        "Connect to a construct" => "Conectarse a un constructo",
        "Connect to a construct…" => "Conectarse a un constructo…",
        "Connect to another construct…" => "Conectar con otro constructo…",
        "Connect to the construct to browse Slack." => "Conecta con el constructo para explorar Slack.",
        "Connect" => "Conectar",
        "Connecting one, if you want" => "Conectar una cuenta opcional",
        "Connecting to another construct" => "Conectando con otro constructo",
        "Connecting" => "Conectando",
        "Context window used" => "Contexto utilizado",
        "Continue when it finishes" => "Continuar al terminar",
        "Continue without copying" => "Continuar sin copiar",
        "Continue without one" => "Continuar sin cuenta",
        "Continue" => "Continuar",
        "Conversation compacted after a pause" => "Conversación compactada tras una pausa",
        "Conversation" => "Conversación",
        "Copied a prompt link" => "Enlace del mensaje copiado",
        "Copied code" => "Código copiado",
        "Copied the output" => "Salida copiada",
        "Copied the reply" => "Respuesta copiada",
        // Portable secrets (K2)
        "Manage provider keys and agent secrets. Choose who can use each agent secret and see when they used it." => {
            "Gestiona las claves de proveedores y los secretos de agentes. Elige quién puede usar cada secreto y consulta cuándo lo usó."
        }
        "Copies of the construct's projects, threads, memory, Board and settings, kept on its machine." => {
            "Copias de proyectos, hilos, memoria, tablero y ajustes guardadas en el equipo del constructo."
        }
        "Copy branch name" => "Copiar nombre de rama",
        "Copy code" => "Copiar código",
        "Copy command" => "Copiar comando",
        "Copy link" => "Copiar enlace",
        "Copy output" => "Copiar salida",
        "Copy path" => "Copiar ruta",
        "Copy prompt link" => "Copiar enlace del mensaje",
        "Copy reply" => "Copiar respuesta",
        "Copy source" => "Copiar código fuente",
        "Copy the line" => "Copiar línea",
        "Copy thread ID" => "Copiar ID del hilo",
        "Copy thread link" => "Copiar enlace del hilo",
        "Copy" => "Copiar",
        "Copying into a loadout" => "Copiando a un perfil",
        "Copy…" => "Copiar…",
        "Could not check the link." => "No se pudo verificar el enlace.",
        "Could not read the hook." => "No se pudo leer el hook.",
        "Couldn't list this folder" => "No se pudo leer esta carpeta",
        "Couldn't load this diff" => "No se pudieron cargar las diferencias",
        "Couldn't open the browser." => "No se pudo abrir el navegador.",
        "Couldn't open this file" => "No se pudo abrir el archivo",
        "Couldn't read issues" => "No se pudieron leer las incidencias",
        "Couldn't read pull requests" => "No se pudieron leer las solicitudes de cambio",
        "Couldn't read the diff" => "No se pudieron leer las diferencias",
        "Couldn't read this issue" => "No se pudo leer la incidencia",
        "Couldn't read this pull request" => "No se pudo leer la solicitud de cambio",
        "Couldn't restore these files" => "No se pudieron restaurar estos archivos",
        "Couldn’t load pull requests" => "No se pudieron cargar las solicitudes de cambio",
        "Couldn’t read the diff" => "No se pudieron leer los cambios",
        "Counts" => "Totales",
        "Create branch" => "Crear rama",
        "Create pull request" => "Crear solicitud de cambio",
        "Create read-only link" => "Crear enlace de solo lectura",
        "Create swarm" => "Crear enjambre",
        "Create" => "Crear",
        "Creating…" => "Creando…",
        "Current checkout" => "Copia actual",
        "Cursor" => "Cursor",
        "Custom endpoint" => "Servidor personalizado",
        "Custom models" => "Modelos personalizados",
        "Custom prices" => "Precios personalizados",
        "Custom…" => "Personalizar…",
        "Cut at the tallest FTLL renders. Open it in the browser to see the rest." => {
            "Se alcanzó la altura máxima de FTLL. Ábrelo en el navegador para ver el resto."
        }
        "Dark" => "Oscuro",
        "Date" => "Fecha",
        "Days" => "Días",
        "Decided" => "Resuelto",
        "Decision" => "Decisión",
        "Decline" => "Rechazar",
        "Decoding" => "Decodificando",
        "Default model" => "Modelo predeterminado",
        "Default" => "Predeterminado",
        "Delete it and its chat" => "Eliminar junto con su chat",
        "Delete the remote branch" => "Eliminar la rama remota",
        "Delete the worktree too?" => "¿Eliminar también el árbol de trabajo?",
        "Delete worktree" => "Eliminar árbol de trabajo",
        "Delete" => "Eliminar",
        "Delete…" => "Eliminar…",
        "Deleting the worktree" => "Eliminando árbol de trabajo",
        "Delivery unconfirmed. It may already have reached the agent." => {
            "Entrega sin confirmar. Es posible que el agente ya haya recibido el mensaje."
        }
        "Denied" => "Denegado",
        "Deny" => "Denegar",
        "Depends on" => "Depende de",
        "Description" => "Descripción",
        "Details" => "Detalles",
        "Details, optional" => "Detalles opcionales",
        "Device" => "Dispositivo",
        "Checking…" => "Comprobando…",
        "Connecting…" => "Conectando…",
        "Not verified" => "Sin verificar",
        "Waiting for load" => "Esperando datos de carga",
        "No machines online" => "Ningún equipo en línea",
        "No host online" => "Ningún anfitrión en línea",
        "Health checks on each machine." => "Comprueba el estado de cada equipo.",
        "Run checks" => "Comprobar",
        "Construct connection" => "Conexión al constructo",
        "Store integrity" => "Integridad de los datos",
        "Agent sessions" => "Sesiones de agentes",
        "Device mirror" => "Duplicación de dispositivos",
        "No completed checks" => "Sin comprobaciones terminadas",
        "1 warning" => "1 aviso",
        "View report" => "Ver informe",
        "Hide report" => "Ocultar informe",
        "Diagnostic report" => "Informe de diagnóstico",
        "Review the report before sharing it." => "Revisa el informe antes de compartirlo.",
        "Diagnostics" => "Diagnóstico",
        "Dictate" => "Dictar",
        "Diff layout" => "Vista de diferencias",
        "Diff" => "Diferencias",
        "Diffs" => "Diferencias",
        "Direct" => "Directa",
        "Direct, on the LAN" => "Directa en la red local",
        "Discard and delete" => "Descartar y eliminar",
        "Discard" => "Descartar",
        "Discarded. It may still have reached the agent." => {
            "Descartado. Es posible que el agente ya lo haya recibido."
        }
        "Disconnected" => "Sin conexión",
        "Disconnected. Reconnect and enter the value again." => {
            "Sin conexión. Vuelve a conectarte e introduce el valor otra vez."
        }
        "Dismiss" => "Descartar",
        "Dismissed" => "Descartada",
        "Do not disturb" => "No molestar",
        "Document" => "Documento",
        "Done" => "Listo",
        "Draft" => "Borrador",
        "Drag to resize the overview" => "Arrastra para cambiar el tamaño del resumen",
        "Drag to resize the panel" => "Arrastra para cambiar el tamaño del panel",
        "Dream nightly" => "Soñar cada noche",
        "Dream now" => "Soñar ahora",
        "Dream when quiet" => "Soñar durante la inactividad",
        "Dreaming" => "Soñando",
        "Dreams" => "Sueños",
        "Drive" => "Unidad",
        "Drop the review comments" => "Descartar comentarios de revisión",
        "Each machine runs its own servers from your loadouts." => {
            "Cada equipo ejecuta los servidores de sus perfiles."
        }
        "Each model gets its own worktree" => "Cada modelo usa su propio árbol de trabajo",
        "Each project's swarm: start, open or stop it, and whether other projects may message it." => {
            "Inicia, abre o detén el enjambre de cada proyecto y decide si acepta mensajes de otros proyectos."
        }
        "Each thread works in its own worktree beside the folder, so your checkout is never touched." => {
            "Cada hilo usa su propio árbol de trabajo junto a la carpeta y conserva intacta tu copia local."
        }
        "Earlier" => "Anteriores",
        "Edit automation" => "Editar automatización",
        "Edit from here" => "Editar desde aquí",
        "Edit name and icon…" => "Editar nombre e icono…",
        "Edit price" => "Editar precio",
        "Edit project name and icon" => "Editar nombre e icono del proyecto",
        "Edit project" => "Editar proyecto",
        "Edit saved view" => "Editar vista guardada",
        "Edit the queued message" => "Edita el mensaje en cola",
        "Edit this file" => "Editar este archivo",
        "Edit with files" => "Editar con archivos",
        "Edit" => "Editar",
        "Edited" => "Editado",
        "Editing" => "Editando",
        "Edits files without asking; asks before commands." => {
            "Edita archivos sin preguntar. Pide permiso para ejecutar comandos."
        }
        "Empty." => "Vacío.",
        "Ended by a signal" => "Finalizado por una señal",
        "Endpoint" => "Servidor",
        "Enter all four rates in dollars per million tokens. Use 0 for a free rate." => {
            "Introduce las cuatro tarifas en dólares por millón de tokens. Usa 0 para las gratuitas."
        }
        "Enter the secret" => "Introduce el secreto",
        "Scale app text relative to the system text size." => {
            "Ajusta el texto de la aplicación en relación con el tamaño del texto del sistema."
        }
        "Every machine gets it, those that join later too." => {
            "La recibirán todos los equipos, incluidos los que añadas después."
        }
        "Every machine in the fleet has its own screen." => "Cada equipo tiene su propia pantalla.",
        "Every machine" => "Todos los equipos",
        "Every" => "Cada",
        "Everything is committed." => "Todos los cambios están confirmados.",
        "Everywhere" => "En todos",
        "Executor holds your tools" => "Executor gestiona tus herramientas",
        "Executor is installed, but it isn't answering." => "Executor está instalado pero no responde.",
        "Executor is running" => "Executor está en marcha",
        "Executor keeps your MCP servers and their keys on the construct, and every machine gets one executor server that finds tools when an agent needs them. Add a server to Executor to sign in to its service there." => {
            "Executor guarda tus servidores MCP y sus claves en el constructo. Cada equipo recibe un servidor de Executor que busca herramientas cuando un agente las necesita. Añade un servidor a Executor para iniciar sesión allí."
        }
        "Executor, through each machine's tunnel" => "Executor, por el túnel de cada equipo",
        "Expand to see all of it." => "Amplía para verlo completo.",
        "Expand" => "Ampliar",
        "Expired, the agent stopped waiting" => "Caducó. El agente dejó de esperar.",
        "FTLL checks its branch out in a new worktree and opens a thread there." => {
            "FTLL abre la rama en un árbol de trabajo nuevo e inicia allí un hilo."
        }
        "FTLL encrypts this value on the construct. Configurations that use this name can access it. The agent receives only the outcome." => {
            "FTLL cifra este valor en el constructo. Las configuraciones que usan este nombre pueden acceder al valor. El agente solo recibe el resultado."
        }
        "FTLL has no hosted telemetry. DO_NOT_TRACK=1 or OTEL_SDK_DISABLED=true on the construct disables local export too." => {
            "FTLL no envía telemetría a un servicio externo. DO_NOT_TRACK=1 u OTEL_SDK_DISABLED=true en el constructo también desactivan la exportación local."
        }
        "FTLL isn't connected to this Mac's construct yet." => {
            "FTLL aún no está conectado al constructo de este Mac."
        }
        "FTLL runs its own opencode serve, or uses one you run. Takes effect when FTLL next starts on that machine." => {
            "FTLL ejecuta opencode serve o usa tu servidor. El cambio se aplica al reiniciar FTLL en ese equipo."
        }
        "Facts" => "Hechos",
        "Failed to edit" => "Error al editar",
        "Failed" => "Error",
        "Failing checks and new comments reach the agent." => {
            "El agente recibirá los errores y los comentarios nuevos."
        }
        "Failing" => "Con errores",
        "Fails" => "Falla",
        "Fetch" => "Obtener",
        "Fetched" => "Obtuvo",
        "Fetching" => "Obteniendo",
        "File" => "Archivo",
        "Files" => "Archivos",
        "Find a provider" => "Buscar un proveedor",
        "Find in diff" => "Buscar en las diferencias",
        "Find in thread" => "Buscar en el hilo",
        "Find in thread, ⌘F" => "Buscar en el hilo, ⌘F",
        "Find or make a branch" => "Buscar o crear una rama",
        "Find" => "Buscar",
        "Finish or stop the current turn before moving this thread." => {
            "Termina o detén el turno antes de mover este hilo."
        }
        "Finish" => "Finalizar",
        "Finished" => "Finalizado",
        "Finishes or fails" => "Termina o falla",
        "Finishes" => "Termina",
        "Firing now" => "Activándose",
        "First project" => "Primer proyecto",
        "Fixing OpenCode" => "Reparando OpenCode",
        "Folder" => "Carpeta",
        "Follow the system appearance" => "Seguir la apariencia del sistema",
        "For me" => "Para mí",
        "Fork from here" => "Bifurcar desde aquí",
        "Fork thread" => "Bifurcar hilo",
        "Forked from" => "Bifurcación de",
        "Forward" => "Adelante",
        "Free" => "Gratis",
        "Fri" => "vie",
        "From everywhere" => "Global",
        "From" => "Desde",
        "Full access" => "Acceso total",
        "Full texture" => "Textura completa",
        "Full" => "Completa",
        "Gather updates for" => "Agrupar novedades durante",
        "General" => "General",
        "Get started" => "Empezar",
        "Git actions" => "Acciones de Git",
        "Give every machine the executor server" => "Dar acceso a Executor a cada equipo",
        "Go to file" => "Ir al archivo",
        "Goal" => "Objetivo",
        "Goes to" => "Se envía a",
        "Grant another round" => "Autorizar otra ronda",
        "Group actions" => "Acciones del grupo",
        "Group by project" => "Agrupar por proyecto",
        "Group by time" => "Agrupar por fecha",
        "Group name" => "Nombre del grupo",
        "Group threads by project" => "Agrupar hilos por proyecto",
        "Group threads by time" => "Agrupar hilos por fecha",
        "Group threads" => "Agrupar hilos",
        "Guide" => "Guía",
        "Handoff" => "Traspaso",
        "Help" => "Ayuda",
        "Hide archived" => "Ocultar archivados",
        "Hide resolved" => "Ocultar resueltos",
        "Hide sidebar" => "Ocultar barra lateral",
        "Hide successful" => "Ocultar las exitosas",
        "Hide the other version" => "Ocultar la otra versión",
        "Hide tools" => "Ocultar herramientas",
        "Hide" => "Ocultar",
        "Hint" => "Pista",
        "History" => "Historial",
        "Hold back notifications at night. Urgent ones still come; the Inbox keeps the rest." => {
            "Silencia las notificaciones nocturnas salvo las urgentes. La bandeja conserva el resto."
        }
        "Hold every notification for a while. The Inbox still keeps everything." => {
            "Silencia todas las notificaciones durante un tiempo. La bandeja conserva todo."
        }
        "How FTLL looks on this device." => "Aspecto de FTLL en este dispositivo.",
        "How many backups stay. After each new one, the oldest beyond this are removed." => {
            "Número de copias guardadas. Al crear otra se eliminan las más antiguas que superen el límite."
        }
        "How many" => "Cantidad",
        "How much dither FTLL draws. Meters and progress stay, because they measure something." => {
            "Intensidad del tramado de FTLL. Se mantienen los indicadores de progreso y las mediciones."
        }
        "How new conversations start." => "Cómo empiezan las conversaciones.",
        "How the diff panel lays changes out." => "Cómo se muestran los cambios en el panel de diferencias.",
        "How threads sit in the sidebar and when they settle." => {
            "Cómo se organizan y se resuelven los hilos de la barra lateral."
        }
        "How" => "Método",
        "Icon" => "Icono",
        "Idle" => "Inactivo",
        "Image" => "Imagen",
        "Import 1 login" => "Importar 1 sesión",
        "Import conversation" => "Importar conversación",
        "Import conversation…" => "Importar conversación…",
        "Import from a machine" => "Importar de un equipo",
        "Import" => "Importar",
        "Imported the conversation. Open it from the sidebar when you're ready." => {
            "Se importó la conversación. Ábrela en la barra lateral cuando quieras."
        }
        "In 1 hour" => "En 1 hora",
        "In 3 hours" => "En 3 horas",
        "In Executor" => "En Executor",
        "In a worktree" => "En un árbol de trabajo",
        "In progress" => "En curso",
        "In review" => "En revisión",
        "In the app on the other device, choose Connect to a construct and paste this link, or scan it." => {
            "En el otro dispositivo, elige Conectarse a un constructo y pega o escanea este enlace."
        }
        "In the folder" => "En la carpeta",
        "In the project's folder, or in a worktree of their own. A project where you chose otherwise keeps its choice." => {
            "En la carpeta del proyecto o en un árbol de trabajo propio. Cada proyecto conserva tu elección."
        }
        "In" => "En",
        "Inbox" => "Bandeja",
        "Index: " => "Índice: ",
        "Input" => "Entrada",
        "Install OpenCode" => "Instalar OpenCode",
        "Install and continue" => "Instalar y continuar",
        "Install it as a service" => "Instalar como servicio",
        "Install the ftll command in your terminal" => "Instalar el comando ftll en el terminal",
        "Install this construct's build on it and restart it; it goes back to its own if the new one doesn't start" => {
            "Instalar la versión de este constructo y reiniciar. Si falla, se recuperará la anterior"
        }
        "Installing Executor" => "Instalando Executor",
        "Installing the ftll command…" => "Instalando el comando ftll…",
        "IntelliJ" => "IntelliJ",
        "Interrupted" => "Interrumpido",
        "Into" => "Destino",
        "Install glab on this machine, then run glab auth login for GitLab." => {
            "Instala glab en este equipo y ejecuta glab auth login para GitLab."
        }
        "Sign in to GitLab with glab auth login on this machine." => {
            "Inicia sesión en GitLab con glab auth login en este equipo."
        }
        "Issues" => "Incidencias",
        "Repository issues" => "Incidencias del repositorio",
        "It clones on the machine you choose, then opens as a project there. Closing this keeps it going." => {
            "Se clonará en el equipo que elijas y se abrirá allí como proyecto. Puedes cerrar esta ventana sin interrumpir la descarga."
        }
        "It dials back on its own and keeps running after the SSH session ends." => {
            "Se reconecta solo y sigue funcionando al cerrar la sesión SSH."
        }
        "It doesn't fire again." => "No volverá a activarse.",
        "It is told no. It can ask again only if someone joins from that machine again." => {
            "Se rechazará el acceso. Para volver a solicitarlo habrá que iniciar otra vinculación desde ese equipo."
        }
        "It is" => "Es",
        "The merge will fail if the branch has changed since you reviewed it." => {
            "La integración fallará si la rama ha cambiado desde la revisión."
        }
        "It's working now. Moving stops its turn first." => {
            "El agente está trabajando. El traslado detendrá el turno."
        }
        "Items · 1 agent and 1 reviewer" => "Elementos · 1 agente y 1 revisor",
        "Items · 1 agent" => "Elementos · 1 agente",
        "Items" => "Elementos",
        "Its agent here starts from a brief of this conversation." => {
            "El agente empezará con un resumen de esta conversación."
        }
        "Its agent's session came along whole." => "Se trasladó la sesión completa del agente.",
        "Its agents run on" => "Los agentes se ejecutan en",
        "Its agents" => "Sus agentes",
        "Its branch is pushed and tracks origin, so Push and pull requests work from here." => {
            "La rama ya se ha subido y sigue a origin. Puedes subir cambios y abrir solicitudes desde aquí."
        }
        "Its chat opens once a machine with this project is online." => {
            "El chat se abrirá cuando se conecte un equipo que tenga este proyecto."
        }
        "Its chat runs on" => "El chat se ejecuta en",
        "Its checks run on it, so they wait until it's back." => {
            "Las comprobaciones se ejecutan en el equipo cuando vuelva a conectarse."
        }
        "Its history went backwards" => "Su historial retrocedió",
        "Its link closes now and it can't link again until it pairs anew. Its threads stay readable here." => {
            "Se cerrará la conexión y será necesario volver a vincular el equipo. Sus hilos seguirán disponibles aquí."
        }
        "Its login expires soon; a machine will refresh it." => {
            "La sesión caduca pronto. Un equipo la renovará."
        }
        "Its plan and working notes" => "Plan y notas de trabajo",
        "Its webhook is ready" => "El webhook está listo",
        "Journal" => "Diario",
        "Jump to latest ↓" => "Ir al final ↓",
        "Just now" => "Ahora mismo",
        "Keep MCP servers per machine" => "Mantener servidores MCP por equipo",
        "Keep my edit" => "Mantener mis cambios",
        "Keep open" => "Mantener abierta",
        "Keep the default branch up to date" => "Mantener al día la rama predeterminada",
        "Keep worktree" => "Conservar árbol de trabajo",
        "Keep" => "Conservar",
        "Keeps" => "Guarda",
        "Kept" => "Guardadas",
        "Key" => "Clave",
        "Keybindings" => "Atajos de teclado",
        "Keyboard shortcuts." => "Atajos de teclado.",
        "Keys, subscription logins and endpoints. The construct keeps them and gives them to every machine." => {
            "Claves, suscripciones y servidores. El constructo los guarda y los distribuye a cada equipo."
        }
        "Labels changed" => "Etiquetas actualizadas",
        "Labels" => "Etiquetas",
        "Language" => "Idioma",
        "Large" => "Grande",
        "Largest" => "Más grandes",
        "Last backup" => "Última copia",
        "Last ran just now" => "Se acaba de ejecutar",
        "Last report" => "Último informe",
        "Last used" => "Último usado",
        "Layout" => "Disposición",
        "Lease" => "Reserva",
        "Leave a comment" => "Dejar un comentario",
        "Leave a comment, or say what to change" => "Deja un comentario o explica qué cambiar",
        "Leave empty to ask the endpoint" => "Déjalo en blanco para consultar el servidor",
        "Let one person wake a swarm from Slack and answer its notices. FTLL shares notice titles and options in your Slack Home tab. Requires SLACK_APP_TOKEN and SLACK_BOT_TOKEN in the construct’s vault." => {
            "Permite que una persona active un enjambre desde Slack y responda a sus avisos. FTLL comparte títulos y opciones en la pestaña Inicio de Slack. Requiere SLACK_APP_TOKEN y SLACK_BOT_TOKEN en la bóveda del constructo."
        }
        "Light" => "Claro",
        "Line comment" => "Comentario de línea",
        "Link one by its number or URL, or open one from the git actions menu." => {
            "Vincula una mediante su número o URL, o abre una en el menú de Git."
        }
        "Link" => "Enlace",
        "Linked now" => "Conectado ahora",
        "Linked threads in the first 100 matches" => "Hilos vinculados en las primeras 100 coincidencias",
        "Linked" => "Vinculado",
        "Listed" => "Enumeró",
        "Listens on" => "Escucha en",
        "Listing this thread's folder." => "Leyendo la carpeta del hilo.",
        "Listing" => "Enumerando",
        "Loaded skill" => "Habilidad cargada",
        "Couldn’t load branches." => "No se pudieron cargar las ramas.",
        "Loading branches" => "Cargando ramas",
        "Loading models…" => "Cargando modelos…",
        "Loading pull requests…" => "Cargando solicitudes de cambio…",
        "Loading skill" => "Cargando habilidad",
        "Loading" => "Cargando",
        "Local checkout" => "Copia local",
        "Local collector" => "Recolector local",
        "Local export is off by default" => "La exportación local está desactivada por defecto",
        "Logins already in a machine's OpenCode come over as accounts every machine gets." => {
            "Las sesiones de OpenCode de un equipo se importan como cuentas para todos los equipos."
        }
        "Looking for your GitHub repositories on this machine." => {
            "Buscando tus repositorios de GitHub en este equipo."
        }
        "Lookout" => "Lookout",
        "MCP servers for agents: one catalog on the construct, synced to the machines that use them." => {
            "Servidores MCP para agentes. El constructo sincroniza su catálogo con los equipos que los usan."
        }
        "Machine name" => "Nombre del equipo",
        "Machine" => "Equipo",
        "Paired machines connect over iroh, encrypted: directly when they can, through a relay when they can't." => {
            "Los equipos vinculados se conectan por iroh, con cifrado: directamente cuando pueden y, si no, a través de un relé."
        }
        "Machines" => "Equipos",
        "Map" => "Mapa",
        "Fleet map" => "Mapa de la flota",
        "Build machine" => "Equipo de compilación",
        "Boat VM" => "Máquina virtual de Boat",
        "Satellite" => "Satélite",
        "Viewer" => "Visor",
        "You are here" => "Estás aquí",
        "Fit" => "Ajustar",
        "Zoom in" => "Acercar",
        "Zoom out" => "Alejar",
        // Roles (O2)
        "This Mac" => "Este Mac",
        "What FTLL keeps on this Mac, and taking all of it back." => {
            "Lo que FTLL guarda en este Mac, y quitarlo todo."
        }
        "Match theme" => "Según el tema",
        "Make active everywhere" => "Activar en todos los equipos",
        "Make active" => "Activar",
        "Make default" => "Usar por defecto",
        "Make it a swarm" => "Convertir en enjambre",
        "Make it a thread" => "Convertir en hilo",
        "Make this edit?" => "¿Aplicar este cambio?",
        "Make this folder a git repository" => "Convertir esta carpeta en un repositorio Git",
        "Make this thread a swarm" => "Convertir este hilo en un enjambre",
        "Make this thread a swarm…" => "Convertir este hilo en un enjambre…",
        "Make thread" => "Crear hilo",
        "Makes the repository with this machine's GitHub sign-in (gh), adds it as origin and pushes the branch." => {
            "Crea el repositorio con la sesión de GitHub de este equipo (gh), lo añade como origin y sube la rama."
        }
        "Making a pairing link" => "Creando un enlace de vinculación",
        "Manage" => "Gestionar",
        "Mark as read" => "Marcar como leído",
        "Mark as unread" => "Marcar como no leído",
        "Mark reviewed" => "Marcar como revisado",
        "Mark thread unread" => "Marcar hilo como no leído",
        "Mark unread" => "Marcar como no leído",
        "Marking ready" => "Marcando como lista",
        "Marks misspelled words as you write a message or an answer, with suggestions in the field's menu." => {
            "Marca errores al redactar mensajes y respuestas. El menú del campo ofrece sugerencias."
        }
        "Match case" => "Distinguir mayúsculas",
        "Member ID" => "ID del miembro",
        "Memory" => "Memoria",
        "Mention the app here to bind a conversation. Replies in that thread reach the swarm." => {
            "Menciona a la aplicación aquí para vincular una conversación. Las respuestas del hilo llegarán al enjambre."
        }
        "Merge commit" => "Commit de integración",
        "Merged" => "Integrada",
        "Merge…" => "Integrar…",
        "Merging" => "Integrando",
        "Message" => "Mensaje",
        "Messages and attachments move. Files stay in the original folder. The thread gets a new link and a fresh agent session with no saved permissions." => {
            "Se moverán los mensajes y adjuntos. Los archivos seguirán en la carpeta original. El hilo tendrá un enlace nuevo y una sesión de agente sin permisos guardados."
        }
        "Messages from other projects" => "Mensajes de otros proyectos",
        "Messages from other projects' swarms are refused." => {
            "Se rechazan mensajes de enjambres de otros proyectos."
        }
        "Messages" => "Mensajes",
        "Mine" => "Mías",
        "Mirror again" => "Volver a sincronizar",
        "Model prices" => "Precios de modelos",
        "Model" => "Modelo",
        "Models (optional)" => "Modelos opcionales",
        "Models a provider serves that OpenCode's catalog doesn't list, added by id." => {
            "Modelos del proveedor ausentes del catálogo de OpenCode. Añádelos por ID."
        }
        "Models" => "Modelos",
        "Models, providers turned off, tools, branch names and when threads settle. Set everywhere, or for one machine or project, which wins." => {
            "Modelos, proveedores desactivados, herramientas, nombres de ramas y cierre de hilos. Los ajustes de equipo o proyecto prevalecen sobre los globales."
        }
        "Mon" => "lun",
        "More editors" => "Más editores",
        "Morning standup" => "Reunión matinal",
        "Motion" => "Movimiento",
        "Move crates to edition 2024" => "Migrar crates a la edición 2024",
        "Move the construct" => "Trasladar el constructo",
        "Move thread to another machine" => "Mover el hilo a otro equipo",
        "Move thread" => "Mover hilo",
        "Move to group" => "Mover a un grupo",
        "Move to group…" => "Mover a un grupo…",
        "Move to machine…" => "Mover a otro equipo…",
        "Move to project" => "Mover a un proyecto",
        "Move to project…" => "Mover a un proyecto…",
        "Move to which machine?" => "¿A qué equipo quieres moverlo?",
        "Move {key} to edition 2024 and fix what breaks" => {
            "Migra {key} a la edición 2024 y corrige los errores"
        }
        "Move" => "Mover",
        "Moved" => "Movido",
        "Moving…" => "Moviendo…",
        "My app" => "Mi aplicación",
        "Name (optional)" => "Nombre opcional",
        "Name the server, and give the command that runs it or its address." => {
            "Indica el nombre del servidor y el comando que lo inicia o su dirección."
        }
        "Name this view" => "Ponle nombre a esta vista",
        "Name" => "Nombre",
        "Navigation" => "Navegación",
        "Needs approval" => "Requiere aprobación",
        "Needs my review" => "Por revisar",
        "Needs signing in again." => "Vuelve a iniciar sesión.",
        "Needs your answer" => "Requiere tu respuesta",
        "Never linked" => "Nunca se ha conectado",
        "New automation" => "Nueva automatización",
        "New comment" => "Nuevo comentario",
        "New group" => "Nuevo grupo",
        "New project" => "Nuevo proyecto",
        "New scratch thread" => "Nuevo hilo temporal",
        "New secret" => "Nuevo secreto",
        "New session in this thread" => "Nueva sesión en este hilo",
        "New session" => "Nueva sesión",
        "New swarm" => "Nuevo enjambre",
        "New swarm…" => "Nuevo enjambre…",
        "Maximize terminal" => "Maximizar terminal",
        "New terminal" => "Nuevo terminal",
        "New thread" => "Nuevo hilo",
        "New threads" => "Hilos nuevos",
        "New worktree" => "Nuevo árbol de trabajo",
        "New" => "Nuevo",
        "Newer version" => "Versión siguiente",
        "Newest" => "Más recientes",
        "Next page" => "Página siguiente",
        "Next panel tab" => "Pestaña siguiente del panel",
        "Next prompt suggestions off" => "Sugerencias desactivadas",
        "Next prompt suggestions on. Each uses one model request." => {
            "Sugerencias activadas. Cada una consume una solicitud al modelo."
        }
        "Next region" => "Región siguiente",
        "Next thread" => "Hilo siguiente",
        "Next week" => "La próxima semana",
        "Next" => "Siguiente",
        "Nightly" => "Nocturna",
        "No account limits available. Refresh to check again." => {
            "No hay límites de cuenta disponibles. Actualiza para volver a consultar."
        }
        "No account yet" => "Aún no hay cuentas",
        "No accounts yet" => "Aún no hay cuentas",
        "No agent backend" => "Sin motor de agente",
        "No artifacts yet" => "Aún no hay artefactos",
        "No automations yet" => "Aún no hay automatizaciones",
        "No branch" => "Sin rama",
        "No branches found" => "No se encontraron ramas",
        "No change in the text." => "No hay cambios en el texto.",
        "No changes to review" => "No hay cambios que revisar",
        "No changes" => "Sin cambios",
        "No checks" => "Sin comprobaciones",
        "No closed issues." => "No hay incidencias cerradas.",
        "No closed pull requests." => "No hay solicitudes cerradas.",
        "No commits on this branch yet." => "Esta rama aún no tiene commits.",
        "No decision yet" => "Sin decisión",
        "No description." => "Sin descripción.",
        "No dreams yet. A dream reads the journal and what the swarm did, folds it into facts and topics, and proposes tasks and habits for you to accept." => {
            "Aún no hay sueños. Cada sueño revisa el diario y la actividad del enjambre, organiza los hechos por temas y propone tareas y hábitos que puedes aceptar."
        }
        "No files changed." => "No se modificó ningún archivo.",
        "No files" => "Sin archivos",
        "No finished runs reported usage in this period." => {
            "Ninguna ejecución finalizada comunicó consumo en este periodo."
        }
        "No forks or subagents" => "Sin bifurcaciones ni subagentes",
        "No goal yet. Tell it in its chat what it's for." => {
            "Aún no hay objetivo. Describe en el chat para qué sirve."
        }
        "No goal yet. Tell the orchestrator what this project is working toward." => {
            "Aún no hay objetivo. Explica al orquestador qué quieres conseguir con este proyecto."
        }
        "No habits proposed yet." => "Aún no hay hábitos propuestos.",
        "No input" => "Sin entrada",
        "No issue open" => "Ninguna incidencia abierta",
        "No machines to run threads" => "No hay equipos para ejecutar hilos",
        "No other machines yet" => "Aún no hay otros equipos",
        "No matches on this page." => "No hay coincidencias en esta página.",
        "No matches" => "Sin coincidencias",
        "No issues match this search." => "No hay incidencias que coincidan con la búsqueda.",
        "No pull requests match this search." => {
            "No hay solicitudes de cambio que coincidan con la búsqueda."
        }
        "No matching recent pull requests" => "No hay solicitudes recientes que coincidan",
        "No notes yet. The orchestrator keeps its index here, with the requests you asked for." => {
            "Aún no hay notas. El orquestador guarda aquí su índice y tus solicitudes."
        }
        "No one holds it." => "Nadie la ha reservado.",
        "No open issues." => "No hay incidencias abiertas.",
        "No open pull requests." => "No hay solicitudes de cambio abiertas.",
        "No other machine has a checkout of this project." => {
            "No hay otro equipo con una copia de este proyecto."
        }
        "No posts yet. Agents post notes, decisions and questions here as they work." => {
            "Aún no hay publicaciones. Los agentes publicarán aquí notas, decisiones y preguntas mientras trabajan."
        }
        "No project yet" => "Aún no hay proyectos",
        "No projects yet" => "Aún no hay proyectos",
        "No provider matches" => "No se encontraron proveedores",
        "No provider yet" => "Aún no hay proveedores",
        "No pull request open" => "Ninguna solicitud abierta",
        "No pull request" => "Sin solicitud de cambio",
        "No pull requests linked to this swarm in the first 100 matches. Try a narrower search." => {
            "Las primeras 100 coincidencias no incluyen solicitudes de cambio de este enjambre. Acota la búsqueda."
        }
        "Threads and branches" => "Hilos y ramas",
        "No matching command" => "No hay comandos que coincidan",
        "Clear the search to see recent threads and commands." => {
            "Borra la búsqueda para ver hilos y comandos recientes."
        }
        "Search threads or run a command" => "Busca hilos o ejecuta un comando",
        "↑ ↓ Navigate" => "↑ ↓ Navegar",
        "↵ Run" => "↵ Ejecutar",
        "↵ Open" => "↵ Abrir",
        "Across all machines" => "En todos los equipos",
        "Waiting for results" => "Esperando resultados",
        "Check your connection and try again." => "Comprueba la conexión y vuelve a intentarlo.",
        "Try a shorter search." => "Prueba con una búsqueda más corta.",
        "No results" => "Sin resultados",
        "No rules yet. The rules are yours: agents read them and never change them. A habit you promote lands here." => {
            "Aún no hay reglas. Solo tú puedes cambiarlas. Los agentes las leen. Aquí aparecerán los hábitos que conviertas en reglas."
        }
        "No servers yet" => "Aún no hay servidores",
        "No swarm yet. An orchestrator plans toward the project's goal and launches agents." => {
            "Aún no hay enjambre. Un orquestador planifica el trabajo y lanza agentes según el objetivo del proyecto."
        }
        "No swarm yet. Start one from a project's menu." => {
            "Aún no hay enjambres. Inicia uno en el menú de un proyecto."
        }
        "No task matches these filters." => "Ninguna tarea coincide con estos filtros.",
        "No tasks yet" => "Aún no hay tareas",
        "No terminal" => "Sin terminal",
        "No text excerpt available" => "No hay ningún fragmento de texto disponible",
        "No threads match." => "No se encontraron hilos.",
        "No threads yet. The orchestrator's agents and your own threads in this project show here." => {
            "Aún no hay hilos. Aquí verás los agentes del orquestador y tus hilos de este proyecto."
        }
        "No usage in this period" => "Sin uso en este periodo",
        "Nobody asked" => "Sin solicitudes",
        "Nobody is waiting on your review." => "Nadie espera tu revisión.",
        "Nobody" => "Nadie",
        "None open" => "Ninguna abierta",
        "None reported" => "Sin información",
        "None yet" => "Aún no hay ninguna",
        "None yet. A batch runs one ask across many agents." => {
            "Aún no hay lotes. Un lote envía una petición a varios agentes."
        }
        "None yet. A schedule or a webhook can wake it." => {
            "Ninguna todavía. Un horario o un webhook puede activarlo."
        }
        "None yet. It launches them as it works." => {
            "Aún no hay agentes. Se iniciarán cuando empiece a trabajar."
        }
        "None yet. Start a thread every morning, wake the swarm when a pull request changes, or let another service call a webhook." => {
            "Aún no hay automatizaciones. Puedes iniciar un hilo cada mañana, activar el enjambre cuando cambie una solicitud de cambio o permitir que otro servicio llame a un webhook."
        }
        "None yet. The orchestrator launches them as it works." => {
            "Aún no hay agentes. El orquestador los iniciará al trabajar."
        }
        "None" => "Ninguno",
        "Not a git repository" => "No es un repositorio Git",
        "Not assigned" => "Sin asignar",
        "Not bound" => "Sin asignar",
        "Not checked yet" => "Sin comprobar",
        "Not connected to this machine yet." => "Aún no hay conexión con este equipo.",
        "Not connected yet." => "Aún sin conexión.",
        "Not fired yet" => "Aún no se ha activado",
        "Not in Executor" => "Fuera de Executor",
        "Not planned" => "No prevista",
        "Not published yet" => "Aún sin publicar",
        "Not sent" => "Sin enviar",
        "Not shown here" => "No se muestra aquí",
        "Not started" => "Sin iniciar",
        "Note" => "Nota",
        "Notes" => "Notas",
        "Nothing brought over" => "No se importó nada",
        "What would you like the agent to do?" => "¿Qué quieres que haga el agente?",
        "Nothing here" => "No hay nada aquí",
        "Nothing in context yet" => "Aún sin contexto",
        "Nothing is archived." => "No hay hilos archivados.",
        "Nothing is assigned to you." => "No tienes nada asignado.",
        "Nothing published yet. Agents publish plans, reports and screenshots here for you to review." => {
            "Aún no hay publicaciones. Los agentes publicarán aquí planes, informes y capturas para que los revises."
        }
        "Nothing reported on this head." => "No hay resultados para este commit.",
        "Nothing to bring over" => "No hay nada que importar",
        "Nothing to do" => "No hay nada que hacer",
        "Nothing to report." => "Sin incidencias.",
        "Nothing to restore" => "Nada que restaurar",
        "Nothing waits on you" => "No tienes nada pendiente",
        "Nothing waits on you." => "No tienes nada pendiente.",
        "Nothing yet. A finished agent wakes the orchestrator." => {
            "Aún no hay actividad. Al terminar un agente, se activa el orquestador."
        }
        "Nothing yet. An agent finishing or asking wakes it." => {
            "Aún no hay actividad. Se activará cuando un agente termine o haga una pregunta."
        }
        "Nothing yet. These are the orchestrator's own rules." => {
            "Aún está vacío. Estas reglas son para el orquestador."
        }
        "Nothing yet. What you write here reaches every one of this swarm's threads before each turn." => {
            "Aún está vacío. Cada hilo del enjambre recibirá este texto antes de cada turno."
        }
        "Nothing." => "Nada.",
        "Notifications" => "Notificaciones",
        "Notify me" => "Avisarme",
        "Now" => "Ahora",
        "Number or URL" => "Número o URL",
        "Off" => "Desactivado",
        "Off: this construct keeps the SSH session open and opens it again when it drops." => {
            "Si se desactiva, el constructo mantiene la sesión SSH y la vuelve a abrir si se interrumpe."
        }
        "Offline. Moves need both machines online." => {
            "Sin conexión. Ambos equipos deben estar conectados para mover un hilo."
        }
        "Online" => "En línea",
        "Offline" => "Sin conexión",
        "Older version" => "Versión anterior",
        "Oldest" => "Más antiguos",
        "On a schedule" => "Con un horario",
        "On the whole document. Select a passage to comment on it." => {
            "Sobre todo el documento. Selecciona un fragmento para comentarlo."
        }
        "On the whole document." => "Sobre todo el documento.",
        "On this device" => "En este dispositivo",
        "On this machine" => "En este equipo",
        "On" => "En",
        "Once" => "Una vez",
        "One ask, many agents. Each item gets its own thread, placed on a machine with room, and the swarm hears once when they have all landed." => {
            "Cada agente recibe la misma petición en un hilo propio, en un equipo disponible. El enjambre recibe un solo aviso cuando todos terminan."
        }
        "One column, or old and new side by side." => "Una columna o las dos versiones en paralelo.",
        "One device is asking to join. Compare its phrase before you let it in." => {
            "Un dispositivo solicita acceso. Compara su frase antes de autorizarlo."
        }
        "One server for every tool" => "Un servidor para todas las herramientas",
        "One you run" => "Gestionado por ti",
        "Only apps on this Mac connect. Other machines can't reach the construct." => {
            "Solo se conectan las aplicaciones de este Mac. Los demás equipos no pueden acceder al constructo."
        }
        "Only events from this Slack workspace reach FTLL." => {
            "FTLL solo acepta eventos de este espacio de Slack."
        }
        "Only the most recent messages fit. Earlier messages will be left out." => {
            "Solo caben los mensajes más recientes. Se omitirán los anteriores."
        }
        "Only these get it. Machines it leaves forget it." => {
            "Solo la recibirán estos equipos. Se eliminará de los demás."
        }
        "Only this person may send messages or answer notices." => {
            "Solo esta persona podrá enviar mensajes o responder a avisos."
        }
        "Only when you ask" => "Solo cuando lo pidas",
        "Open FTLL" => "Abrir FTLL",
        "Open Machines" => "Abrir Equipos",
        "Open a side chat first, then add files or context there." => {
            "Abre primero un chat paralelo y añade allí archivos o contexto."
        }
        "Open a side chat, like /side" => "Abrir un chat paralelo, como /side",
        "Open as a draft" => "Abrir como borrador",
        "Open diff" => "Abrir diferencias",
        "Open file" => "Abrir archivo",
        "Open files in" => "Abrir archivos con",
        "Open in browser" => "Abrir en el navegador",
        "Open in new window" => "Abrir en otra ventana",
        "Open in" => "Abrir en",
        "Open on GitHub" => "Abrir en GitHub",
        "Open settings: Accounts" => "Abrir ajustes de cuentas",
        "Open settings: Appearance" => "Abrir ajustes de apariencia",
        "Open settings: Backups" => "Abrir ajustes de copias de seguridad",
        "Open settings: Chat" => "Abrir ajustes de chat",
        "Open settings: Diagnostics" => "Abrir diagnóstico",
        "Open settings: Diffs" => "Abrir ajustes de diferencias",
        "Open settings: General" => "Abrir ajustes generales",
        "Open settings: Providers and models" => "Abrir ajustes de proveedores y modelos",
        "Open settings: Source control" => "Abrir ajustes de control de versiones",
        "Open settings: Threads" => "Abrir ajustes de hilos",
        "Open settings: Tools" => "Abrir ajustes de herramientas",
        "Open settings: Usage" => "Abrir ajustes de uso",
        "Open settings: Worktrees" => "Abrir ajustes de árboles de trabajo",
        "Open the chat" => "Abrir el chat",
        "Open the file in the favourite editor" => "Abrir el archivo en el editor preferido",
        "Open the page" => "Abrir la página",
        "Open swarm" => "Abrir enjambre",
        "Answer" => "Responder",
        "Confirm" => "Confirmar",
        "Open swarm Board" => "Abrir el tablero del enjambre",
        "Open this project's swarm" => "Abrir el enjambre del proyecto",
        "Open thread 1" => "Abrir hilo 1",
        "Open thread 2" => "Abrir hilo 2",
        "Open thread 3" => "Abrir hilo 3",
        "Open thread 4" => "Abrir hilo 4",
        "Open thread 5" => "Abrir hilo 5",
        "Open thread 6" => "Abrir hilo 6",
        "Open thread 7" => "Abrir hilo 7",
        "Open thread 8" => "Abrir hilo 8",
        "Open thread 9" => "Abrir hilo 9",
        "Open thread" => "Abrir hilo",
        "Open threads nobody touched for this many days move to Settled. 0 never settles them." => {
            "Los hilos sin actividad durante estos días pasan a Resueltos. Usa 0 para desactivarlo."
        }
        "Open threads" => "Hilos abiertos",
        "Open usage" => "Ver uso",
        "Open" => "Abrir",
        "OpenCode default" => "Predeterminado de OpenCode",
        "OpenCode has no automatic review, so this asks like Approval required." => {
            "OpenCode no tiene revisión automática. Este modo pide permiso igual que el de aprobación obligatoria."
        }
        "OpenCode hasn't listed its providers" => "OpenCode aún no ha indicado sus proveedores",
        "OpenCode isn't answering" => "OpenCode no responde",
        "OpenCode needs installing" => "Hace falta instalar OpenCode",
        "OpenCode on the machine running the construct" => "OpenCode en el equipo del constructo",
        "OpenCode server" => "Servidor de OpenCode",
        "OpenCode" => "OpenCode",
        "OpenTelemetry" => "OpenTelemetry",
        "Opening the Board." => "Abriendo el tablero.",
        "Or on one machine" => "O en un equipo",
        "Or one machine" => "O un equipo",
        "Or one project" => "O un proyecto",
        "Or type your own" => "O escribe la tuya",
        "Orchestrator model · change" => "Modelo del orquestador · cambiar",
        "Orchestrator" => "Orquestador",
        "Other custom prices" => "Otros precios personalizados",
        "Other machines" => "Otros equipos",
        "Other projects' swarms may message it and set it up." => {
            "Los enjambres de otros proyectos pueden enviarle mensajes y configurarlo."
        }
        "Others" => "Otros",
        "Outbox" => "Bandeja de salida",
        "Outdated" => "Desactualizado",
        "Output" => "Salida",
        "Outside folder" => "Carpeta externa",
        "Over SSH" => "Por SSH",
        "Override the reported cost for a model in US dollars per million tokens." => {
            "Sustituye el coste indicado para un modelo en dólares por millón de tokens."
        }
        "POST to this address with the secret as a bearer token. The secret shows this once; make a new one from the automation if it is lost." => {
            "Envía una solicitud POST a esta dirección con el secreto como token de portador. Solo se muestra una vez. Si lo pierdes, genera otro en la automatización."
        }
        "Packing its conversation and work" => "Empaquetando la conversación y el trabajo",
        "Pair a machine to run threads on it. Its agents, files and git stay on it." => {
            "Vincula un equipo para ejecutar hilos allí. Sus agentes, archivos y Git se quedarán en ese equipo."
        }
        "Pair a machine" => "Vincular un equipo",
        "Pair an app" => "Vincular una aplicación",
        "Pair machines, see their load and backend, approve devices and connect to another construct." => {
            "Vincula equipos, consulta su carga y su motor, autoriza dispositivos y conéctate a otro constructo."
        }
        "Options" => "Opciones",
        "Pairing link" => "Enlace de vinculación",
        "Panel" => "Panel",
        "Paper or dark ground. System follows macOS." => "Fondo claro u oscuro. Sistema sigue macOS.",
        "Parity" => "Paridad",
        "Passed" => "Correcta",
        "Passing" => "Correctas",
        "Paste a key" => "Pegar clave",
        "Paste a link from the other construct's Machines screen (Pair a machine, then App). This app then shows that construct's machines and threads. The link names the construct's key, so nothing else can stand in for it." => {
            "Pega el enlace de la pantalla Equipos del otro constructo (Vincular un equipo, luego Aplicación). Verás sus equipos e hilos. El enlace identifica su clave para impedir suplantaciones."
        }
        "Paste a link" => "Pegar enlace",
        "Paste the code the page shows" => "Pega el código que muestra la página",
        "Paste the endpoint's key first." => "Primero pega la clave del servidor.",
        "Paste the endpoint's key" => "Pega la clave del servidor",
        "Paste the key first." => "Primero pega la clave.",
        "Paste the link its Machines screen or `ftll pair` gives, and compare the six words." => {
            "Pega el enlace de la pantalla Equipos o de `ftll pair` y compara las seis palabras."
        }
        "Path" => "Ruta",
        "Pause notifications" => "Pausar notificaciones",
        "Pause" => "Pausar",
        "Paused" => "En pausa",
        "Pick a time within a year." => "Elige una fecha dentro de un año.",
        "Pick an artifact" => "Elige un artefacto",
        "Pick one from the list." => "Elige una de la lista.",
        "Pick the model for this thread" => "Elegir modelo para este hilo",
        "Pillars of Creation" => "Pilares de la Creación",
        "Pin or unpin thread" => "Fijar o desfijar hilo",
        "Pin project" => "Fijar proyecto",
        "Pin" => "Fijar",
        "Pinned" => "Fijado",
        "Plan" => "Plan",
        "Post comment" => "Publicar comentario",
        "Post reply" => "Publicar respuesta",
        "Posting" => "Publicando",
        "Posts" => "Publicaciones",
        "Press + to add a repo." => "Pulsa + para añadir un repositorio.",
        "https://github.com/owner/name or owner/name" => "https://github.com/owner/name o owner/name",
        "Press an action, then its new keys. Backspace leaves it unbound, esc keeps what it had. The same list is in keybindings.json in FTLL's data folder." => {
            "Pulsa una acción y luego las nuevas teclas. Retroceso elimina el atajo y Esc conserva el anterior. Encontrarás la misma lista en keybindings.json, en la carpeta de datos de FTLL."
        }
        "Press keys" => "Pulsa las teclas",
        "Live" => "En directo",
        "Preview" => "Vista previa",
        "Previous panel tab" => "Pestaña anterior del panel",
        "Previous region" => "Región anterior",
        "Previous thread" => "Hilo anterior",
        "Previous worktrees" => "Árboles de trabajo anteriores",
        "Previous" => "Anterior",
        "Priority" => "Prioridad",
        "Private" => "Privado",
        "Profile" => "Perfil",
        "Project actions" => "Acciones del proyecto",
        "Project folder" => "Carpeta del proyecto",
        "Project name" => "Nombre del proyecto",
        "Project scripts" => "Scripts del proyecto",
        "Project" => "Proyecto",
        "Projects" => "Proyectos",
        "Projects, threads, loadouts and the keys to your tools" => {
            "Proyectos, hilos, perfiles y claves de tus herramientas"
        }
        "Promote to rules" => "Convertir en regla",
        "Proposed habits" => "Hábitos propuestos",
        "Provider" => "Proveedor",
        "Providers agents may not use. Off for a machine, its OpenCode refuses them; off for a project, its new threads can't pick them." => {
            "Proveedores que los agentes no pueden usar. En un equipo, OpenCode los rechaza. En un proyecto, los hilos nuevos no pueden elegirlos."
        }
        "Providers and models" => "Proveedores y modelos",
        "Providers" => "Proveedores",
        "Public" => "Público",
        "Publish this project to GitHub" => "Publicar este proyecto en GitHub",
        "Publish to GitHub" => "Publicar en GitHub",
        "Publish to GitHub…" => "Publicar en GitHub…",
        "Publish" => "Publicar",
        "Published" => "Publicado",
        "Pull request description" => "Descripción de la solicitud",
        "Pull request number or URL" => "Número o URL de la solicitud",
        "Pull request title" => "Título de la solicitud",
        "Pull request" => "Solicitud de cambio",
        "Pull requests need GitHub sign-in. Run gh auth login on this machine." => {
            "Inicia sesión en GitHub para usar solicitudes de cambio. Ejecuta gh auth login en este equipo."
        }
        "Pull requests need the GitHub CLI. Install gh on this machine, then run gh auth login." => {
            "Las solicitudes de cambio requieren la CLI de GitHub. Instala gh en este equipo y ejecuta gh auth login."
        }
        "Pull requests" => "Solicitudes de cambio",
        "Pull" => "Descargar cambios",
        "Pulling" => "Descargando cambios",
        "Push and open PR" => "Subir y abrir PR",
        "Push without hooks" => "Subir sin ejecutar hooks",
        "Push" => "Subir",
        "Put the files back as they were before this message, then edit it" => {
            "Restaurar el estado de los archivos anterior a este mensaje y editarlo"
        }
        "Question" => "Pregunta",
        "Queue a follow-up" => "Añade otro mensaje a la cola",
        "Queue the message" => "Poner el mensaje en cola",
        "Queue" => "Poner en cola",
        "Quiet hours" => "Horario de silencio",
        "Quiet texture" => "Textura suave",
        "Quiet" => "Discreto",
        "Quiet: only urgent things. Balanced: anything that waits on you. Active: every update a swarm sends." => {
            "Discreto avisa solo de lo urgente. Equilibrado avisa de lo que requiere tu atención. Activo avisa de cada novedad del enjambre."
        }
        "Quit FTLL first. The state before is kept as a backup, so a restore can be undone." => {
            "Primero sal de FTLL. Se guardará una copia del estado anterior para poder deshacer la restauración."
        }
        "Quit FTLL" => "Salir de FTLL",
        "Quit" => "Salir",
        "Quote" => "Citar",
        "Quoted:" => "Cita:",
        "Ran code" => "Ejecutó código",
        "Ran" => "Ejecutó",
        "Read aloud" => "Leer en voz alta",
        "Read once from 1Password" => "Leer una vez desde 1Password",
        "Read" => "Leer",
        "Reading 1 file" => "Leyendo 1 archivo",
        "Reading Claude Code, OpenCode, Codex and Cursor" => "Leyendo Claude Code, OpenCode, Codex y Cursor",
        "Reading Slack…" => "Consultando Slack…",
        "Loading details." => "Cargando detalles.",
        "Loading changes." => "Cargando los cambios.",
        "Loading the diff." => "Cargando las diferencias.",
        "Reading the diff on this machine." => "Leyendo las diferencias en este equipo.",
        "Reading the diff. You can keep reviewing." => "Leyendo los cambios. Puedes seguir revisándolos.",
        "Reading the file on its machine." => "Leyendo el archivo en su equipo.",
        "Reading the journal and what the swarm did since the last dream." => {
            "Leyendo el diario y la actividad del enjambre desde el último sueño."
        }
        "Reading the report…" => "Leyendo el informe…",
        "Reading this Mac's setups" => "Leyendo los ajustes de este Mac",
        "Reading this repository's scripts." => "Leyendo los scripts del repositorio.",
        "Reading usage…" => "Leyendo el uso…",
        "Reading" => "Leyendo",
        "Reading…" => "Leyendo…",
        "Ready first" => "Primero los listos",
        "Ready for review" => "Lista para revisión",
        "Ready" => "Listo",
        "Rebase and merge" => "Reorganizar e integrar",
        "Rebase" => "Rebase",
        "Recent" => "Recientes",
        "Recommended" => "Recomendado",
        "Reconnecting" => "Reconectando",
        "Reduced" => "Reducido",
        "Refresh" => "Actualizar",
        "Regenerate title" => "Volver a generar el título",
        "Regular expression" => "Expresión regular",
        "Related" => "Relacionado",
        "Relayed through n0" => "Mediante n0",
        "Relayed through the construct" => "Mediante el constructo",
        "Relay" => "Relé",
        "Relayed" => "Mediante relé",
        "Reload" => "Volver a cargar",
        "Remaining changes" => "Cambios restantes",
        "Reminder set" => "Recordatorio programado",
        "Remote" => "Remoto",
        "Remove a saved view to make room." => "Quita una vista guardada para hacer sitio.",
        "Remove account" => "Quitar cuenta",
        "Remove comment" => "Quitar comentario",
        "Remove from group" => "Quitar del grupo",
        "Remove worktrees of archived threads" => "Eliminar árboles de trabajo de hilos archivados",
        "Remove" => "Quitar",
        "Rename group" => "Cambiar nombre del grupo",
        "Rename group…" => "Cambiar nombre del grupo…",
        "Rename thread" => "Cambiar nombre del hilo",
        "Rename" => "Cambiar nombre",
        "Rendering" => "Renderizando",
        "Reopen" => "Reabrir",
        "Reopened" => "Reabierta",
        "Reopening" => "Reabriendo",
        "Reply to this thread" => "Responder a este hilo",
        "Reply" => "Responder",
        "Report" => "Informe",
        "Repository" => "Repositorio",
        "Request changes" => "Solicitar cambios",
        "Requesting changes" => "Solicitando cambios",
        "Required checks or reviews are missing. The merge may fail." => {
            "Faltan comprobaciones o revisiones obligatorias. La integración podría fallar."
        }
        "Reset" => "Restablecer",
        "Resolve" => "Resolver",
        "Restart to update" => "Reiniciar para actualizar",
        "Restore split" => "Restaurar división",
        "Restore a backup" => "Restaurar una copia",
        "Restore files to before the last turn" => {
            "Restaurar los archivos al estado anterior al último turno"
        }
        "Restore files to before this turn" => "Restaurar los archivos al estado anterior a este turno",
        "Restore files to before this turn?" => "¿Restaurar los archivos al estado anterior a este turno?",
        "Restore files" => "Restaurar archivos",
        "Restore or move" => "Restaurar o trasladar",
        "Restore" => "Restaurar",
        "Results" => "Resultados",
        "Resume the swarm" => "Reanudar el enjambre",
        "Resume when it resets" => "Reanudar al restablecerse",
        "Resume" => "Reanudar",
        "Retry move" => "Reintentar traslado",
        "Retry" => "Reintentar",
        "Return to search" => "Volver a la búsqueda",
        "Revert this run" => "Revertir esta ejecución",
        "Reverting" => "Revirtiendo",
        "Return" => "Intro",
        "Review comment" => "Comentario de revisión",
        "Review posted" => "Revisión publicada",
        "Review requested" => "Revisión solicitada",
        "Review the request in the composer. Sending it lets the agent start work on the project." => {
            "Revisa el mensaje en el redactor. Al enviarlo, el agente podrá empezar a trabajar en el proyecto."
        }
        "Review" => "Revisión",
        "Reviewers updated" => "Revisores actualizados",
        "Reviews" => "Revisiones",
        "Reviewing" => "Revisando",
        "Revoke link" => "Revocar enlace",
        "Revoke" => "Revocar",
        "Rewrite guide" => "Reescribir guía",
        "Rules agents proposed. They wait on probation until you keep, dismiss or promote them." => {
            "Reglas propuestas por los agentes. Siguen a prueba hasta que las conserves, descartes o conviertas en reglas."
        }
        "Rules every one of its threads gets, each turn" => "Reglas que recibe cada hilo en cada turno",
        "Rules" => "Reglas",
        "Run Git hooks for this push?" => "¿Ejecutar los hooks de Git al subir?",
        "Run Git hooks when publishing?" => "¿Ejecutar los hooks de Git al publicar?",
        "Run by FTLL" => "Gestionado por FTLL",
        "Run new threads without it" => "Omitirla en hilos nuevos",
        "Run now" => "Ejecutar ahora",
        "Copy this command and run it on the other machine, then start its satellite there. It joins under the name it runs as." => {
            "Copia este comando y ejecútalo en el otro equipo; luego inicia allí su satélite. Se unirá con el nombre que use al ejecutarse."
        }
        "Run these commands?" => "¿Ejecutar estos comandos?",
        "Run this command?" => "¿Ejecutar este comando?",
        "Run without project config" => "Ejecutar sin configuración del proyecto",
        "Run" => "Ejecutar",
        "Running code" => "Ejecutando código",
        "Running the agent check" => "Verificando el agente",
        "Running" => "En ejecución",
        "Runs commands and edits files without asking. Publishing an artifact still asks, as OpenCode never lets a blanket grant cover it." => {
            "Ejecuta comandos y edita archivos sin preguntar. OpenCode siempre pide permiso para publicar un artefacto."
        }
        "Runs on each machine that uses it" => "Se ejecuta en cada equipo que lo usa",
        "Runs on" => "Se ejecuta en",
        "Sat" => "sáb",
        "Save as PNG" => "Guardar como PNG",
        "Save machines" => "Guardar equipos",
        "Save price" => "Guardar precio",
        "Save the current filter, search and sort order on this device." => {
            "Guardar en este dispositivo el filtro, la búsqueda y el orden actuales."
        }
        "Save to vault" => "Guardar en la bóveda",
        "Save visual" => "Guardar gráfico",
        "Save" => "Guardar",
        "Saved views" => "Vistas guardadas",
        "Saving" => "Guardando",
        "Saving…" => "Guardando…",
        "Say how often, as a whole number." => "Indica la frecuencia con un número entero.",
        "Schedule" => "Programación",
        "Schedules, webhooks and finished threads that start work on your machines. The construct keeps the time, so they fire while this app is closed." => {
            "Los horarios, los webhooks y los hilos que terminan pueden iniciar tareas en tus equipos. El constructo controla los horarios aunque cierres la aplicación."
        }
        "Scratch" => "Temporal",
        "Scripts" => "Scripts",
        "Search files and folders" => "Buscar archivos y carpetas",
        "Contents" => "Contenido",
        "Showing the first matches only." => "Solo se muestran las primeras coincidencias.",
        "Search stopped after 10 seconds." => "La búsqueda se detuvo a los 10 segundos.",
        "The machine disconnected during the search." => "La máquina se desconectó durante la búsqueda.",
        "The folder has more files than are indexed." => "Hay archivos sin indexar en la carpeta.",
        "Save changes" => "Guardar cambios",
        "Search in files" => "Buscar en archivos",
        "Search isn't available on this connection." => "La búsqueda no está disponible en esta conexión.",
        "Search issues" => "Buscar incidencias",
        "Search models" => "Buscar modelos",
        "Search pull requests" => "Buscar solicitudes de cambio",
        "Clear search" => "Borrar búsqueda",
        "Couldn’t search messages." => "No se pudo buscar en los mensajes.",
        "Search settings" => "Buscar ajustes",
        "Search thread titles and what was said in them." => "Busca en los títulos y mensajes de los hilos.",
        "Search threads" => "Buscar hilos",
        "Search" => "Buscar",
        "Searched the web" => "Buscó en la web",
        "Searched" => "Buscó",
        "Searching files…" => "Buscando archivos…",
        "Searching the web" => "Buscando en la web",
        "Searching" => "Buscando",
        "Searching…" => "Buscando…",
        "Secret value" => "Valor secreto",
        "See the other version" => "Ver la otra versión",
        "Select a thread in this project to add a guide from its model." => {
            "Selecciona un hilo de este proyecto para que su modelo cree una guía."
        }
        "Select all" => "Seleccionar todo",
        "Select lines on one side of the diff." => "Selecciona líneas de un solo lado de la comparación.",
        "Select none" => "Quitar selección",
        "Selected" => "Seleccionado",
        "Start your first thread" => "Inicia tu primer hilo",
        "Send and go to the next thread" => "Enviar e ir al hilo siguiente",
        "Send and start a new thread" => "Enviar e iniciar un hilo",
        "Send now" => "Enviar ahora",
        "Send or put aside your draft before moving this thread." => {
            "Envía o guarda el borrador antes de mover este hilo."
        }
        "Send or put aside your draft before setting up the swarm." => {
            "Envía o guarda el borrador antes de configurar el enjambre."
        }
        "Send this web request?" => "¿Enviar esta solicitud web?",
        "Send to multiple models…" => "Enviar a varios modelos…",
        "Send traces, warnings and resource metrics to a local OTLP/HTTP collector. Clear the address to stop." => {
            "Envía trazas, advertencias y métricas de recursos a un recolector OTLP/HTTP local. Borra la dirección para detener el envío."
        }
        "Send when it's back" => "Enviar al reconectar",
        "Send" => "Enviar",
        "Server address" => "Dirección del servidor",
        "Server password" => "Contraseña del servidor",
        "Server" => "Servidor",
        "Servers" => "Servidores",
        "Session" => "Sesión",
        "Set everywhere" => "Definido para todos",
        "Set price" => "Fijar precio",
        "Set up again" => "Volver a configurar",
        "Set up later" => "Configurar después",
        "Set up project swarm…" => "Configurar enjambre del proyecto…",
        "Settings changed somewhere else first. They show as they are now; make your change again." => {
            "Los ajustes ya habían cambiado en otro lugar. Vuelve a aplicar tu cambio sobre los valores actuales."
        }
        "Settings sections" => "Secciones de ajustes",
        "Settings" => "Ajustes",
        "Settle idle threads after" => "Resolver hilos inactivos tras",
        "Settle or unsettle thread" => "Resolver o reabrir hilo",
        "Settle when the pull request merges" => "Resolver al integrar la solicitud de cambio",
        "Settle" => "Resolver",
        "Settled" => "Resuelto",
        "Setup" => "Configuración inicial",
        "Several projects share this name. Use the project ID in the link." => {
            "Hay varios proyectos con este nombre. Usa el ID del proyecto en el enlace."
        }
        "Share" => "Compartir",
        "Shorten the search before saving." => "Acorta la búsqueda antes de guardarla.",
        "Shift+Return" => "Mayús+Intro",
        "Show patch" => "Mostrar parche",
        "Show all" => "Mostrar todo",
        "Show archived" => "Mostrar archivados",
        "Show automations" => "Mostrar automatizaciones",
        "Show fewer tool calls" => "Mostrar menos llamadas",
        "Show file" => "Mostrar archivo",
        "Show inbox" => "Mostrar bandeja",
        "Show its terminal" => "Mostrar su terminal",
        "Show less" => "Mostrar menos",
        "Show machines" => "Mostrar equipos",
        "Show or hide the diff" => "Mostrar u ocultar las diferencias",
        "Show or hide the files" => "Mostrar u ocultar archivos",
        "Show or hide the right panel" => "Mostrar u ocultar el panel derecho",
        "Show or hide the sidebar" => "Mostrar u ocultar la barra lateral",
        "Show or hide the terminal" => "Mostrar u ocultar el terminal",
        "Show progress and final counts only." => "Mostrar solo el progreso y las cifras finales.",
        "Show sidebar" => "Mostrar barra lateral",
        "Show the list" => "Mostrar lista",
        "Show threads" => "Mostrar hilos",
        "Showing settings for" => "Mostrando ajustes de",
        "Showing" => "Mostrando",
        "Sidebar backdrop" => "Fondo de la barra lateral",
        "Sidebar" => "Barra lateral",
        "Sign in again" => "Volver a iniciar sesión",
        "Sign in with a subscription, paste a key or connect an endpoint. Every machine gets it." => {
            "Inicia sesión con una suscripción, pega una clave o conecta un servidor. La cuenta se comparte con cada equipo."
        }
        "Sign in with a subscription, paste an API key or connect your own endpoint. The construct keeps it, and every machine you add gets it. OpenCode's free models work without one." => {
            "Inicia sesión con una suscripción, pega una clave de API o conecta tu propio servicio. El constructo guarda la cuenta y la comparte con cada equipo que añadas. Los modelos gratuitos de OpenCode funcionan sin cuenta."
        }
        "Sign in" => "Iniciar sesión",
        "Skill" => "Habilidad",
        "Skip for now" => "Omitir por ahora",
        "Skipped" => "Omitida",
        "Slack" => "Slack",
        "Small" => "Pequeño",
        "Smallest" => "Más pequeños",
        "Snooze thread until…" => "Posponer hilo hasta…",
        "Snooze until" => "Posponer hasta",
        "Snooze until…" => "Posponer hasta…",
        "Snooze" => "Posponer",
        "Snoozed" => "Pospuesto",
        "Snooze…" => "Posponer…",
        "Some have no value here; set them later in Settings." => {
            "Algunos aún no tienen valor. Podrás asignarlo en Ajustes."
        }
        "Open the pull request in your browser to see the full diff." => {
            "Abre la solicitud en el navegador para ver todos los cambios."
        }
        "Someone" => "Alguien",
        "Something on the Board waits on you" => "Algo en el tablero requiere tu atención",
        "Something went wrong." => "Se produjo un error.",
        "Sort" => "Ordenar",
        "Sounion at sunset" => "Atardecer en Sunión",
        "Source control" => "Control de versiones",
        "Source" => "Código fuente",
        "Space" => "Espacio",
        "Spend" => "Gasto",
        "Split below" => "Dividir debajo",
        "Split beside" => "Dividir a la derecha",
        "Split" => "En paralelo",
        "Springs and the dither reveals. System follows the reduce motion setting." => {
            "Animaciones y transiciones del tramado. Sistema respeta la preferencia de reducir movimiento."
        }
        "Squash and merge" => "Combinar e integrar",
        "Squash" => "Combinar",
        "Start OpenCode again" => "Reiniciar OpenCode",
        "Start a batch" => "Iniciar lote",
        "Start a fresh session in this thread" => "Iniciar una sesión nueva en este hilo",
        "Start a swarm first: a batch belongs to one." => "Primero inicia un enjambre para el lote.",
        "Start a swarm for this project" => "Iniciar un enjambre para este proyecto",
        "Start a swarm" => "Iniciar un enjambre",
        "Start a thread" => "Iniciar un hilo",
        "Start batch" => "Iniciar lote",
        "Start it and check it answers" => "Iniciarlo y comprobar que responde",
        "Start new threads" => "Iniciar hilos nuevos",
        "Start one reviewer per successful result and include both answers in the report." => {
            "Asignar un revisor a cada resultado satisfactorio e incluir ambas respuestas en el informe."
        }
        "Start swarm" => "Iniciar enjambre",
        "Start this project's swarm before comparing models." => {
            "Inicia el enjambre de este proyecto antes de comparar modelos."
        }
        "Start thread" => "Iniciar hilo",
        "Start with a project" => "Empieza con un proyecto",
        "Starting a new session…" => "Iniciando una sesión nueva…",
        "Starting a terminal" => "Iniciando terminal",
        "Starting a thread" => "Iniciando hilo",
        "Starting this swarm." => "Iniciando el enjambre.",
        "Starting" => "Iniciando",
        "Starting…" => "Iniciando…",
        "Starts the agent over in this thread, as /clear does. The turns so far stay in view." => {
            "Reinicia el agente en este hilo, como /clear. Los turnos anteriores siguen visibles."
        }
        "Status" => "Estado",
        "Steer the agent with the message" => "Orientar al agente con el mensaje",
        "Steer the agent" => "Orienta al agente",
        "Steer" => "Orientar",
        "Stop and move" => "Detener y mover",
        "Stop clone" => "Detener clonación",
        "Stop dreams when quiet" => "Detener sueños durante la inactividad",
        "Stop nightly dreams" => "Detener sueños nocturnos",
        "Stop reading" => "Detener lectura",
        "Stop swarm" => "Detener enjambre",
        "Stop the current run or wait for it to finish before changing the goal." => {
            "Detén la ejecución actual o espera a que termine antes de cambiar el objetivo."
        }
        "Stop the run" => "Detener la ejecución",
        "Stop the swarm" => "Detener el enjambre",
        "Stop thread" => "Detener hilo",
        "Stop waiting" => "Dejar de esperar",
        "Stop" => "Detener",
        "Stopped waiting. Whatever the construct already copied stays in the loadout." => {
            "Se dejó de esperar. Se conserva lo que ya copió el constructo."
        }
        "Stopped" => "Detenido",
        "Stopped, waiting on you" => "Detenido, pendiente de ti",
        "Stopped. Its memory, Board and threads stay; starting it again picks them up." => {
            "Detenido. Se conservan su memoria, tablero e hilos para cuando lo reinicies."
        }
        "Stored encrypted on the construct, never shown." => {
            "Se guardan cifrados en el constructo y no se muestran."
        }
        "Stored in" => "Ubicación",
        "Submit" => "Enviar",
        "Subscription" => "Suscripción",
        "Summarize the conversation to free the context window" => {
            "Resumir la conversación para liberar contexto"
        }
        "Summary" => "Resumen",
        "Sun" => "dom",
        "Swarm overview" => "Resumen del enjambre",
        "Swarm project ID" => "ID del proyecto del enjambre",
        "Swarm updates that don't need you come as one notification this often." => {
            "Las novedades del enjambre que no requieren tu atención se agrupan en una notificación cada cierto tiempo."
        }
        "Swarm · paused" => "Enjambre · en pausa",
        "Swarm" => "Enjambre",
        "Swarms" => "Enjambres",
        "System" => "Sistema",
        "Tab to use" => "Tab para usar",
        "Taken by hand" => "Manual",
        "Tasks" => "Tareas",
        "Terminal output:" => "Salida del terminal:",
        "Terminal" => "Terminal",
        "Terminals for this thread open here." => "Aquí se abren los terminales de este hilo.",
        "Test" => "Probar",
        "Text model" => "Modelo de texto",
        "This model" => "Este modelo",
        "Back to draft" => "Volver al borrador",
        "Text size" => "Tamaño del texto",
        "Text" => "Texto",
        "Texture off" => "Sin textura",
        "Texture" => "Textura",
        "That file is outside this project" => "El archivo está fuera de este proyecto",
        "That isn't an ftll:// link." => "No es un enlace ftll://.",
        "That link is too long to be an FTLL link." => "El enlace es demasiado largo para FTLL.",
        "That prompt link has no prompt." => "El enlace no incluye ningún mensaje.",
        "That prompt link isn't encoded properly." => "El enlace del mensaje está mal codificado.",
        "That prompt link's prompt is longer than a message can be." => {
            "El texto del enlace supera el límite de un mensaje."
        }
        "That thread isn't on this construct, or it was deleted." => {
            "El hilo no está en este constructo o se ha eliminado."
        }
        "That thread link is not one FTLL wrote." => "FTLL no creó ese enlace de hilo.",
        "That time has passed." => "Esa hora ya pasó.",
        "The address of the OpenCode server you run, such as http://127.0.0.1:4096." => {
            "Dirección del servidor OpenCode que ejecutas, por ejemplo http://127.0.0.1:4096."
        }
        "The agent asked for something FTLL can't show yet. Dismiss it to let the agent go on." => {
            "El agente solicitó algo que FTLL aún no puede mostrar. Descarta la solicitud para que continúe."
        }
        "The agent asks you a question" => "El agente te hace una pregunta",
        "The agent check failed" => "Falló la verificación del agente",
        "The agent check passed" => "Se verificó el agente",
        "The agent finished" => "El agente ha terminado",
        "The agent hasn't made a plan in this thread." => {
            "El agente aún no ha preparado un plan para este hilo."
        }
        "The agent starts fresh. It sees the imported text only if you send the attachment." => {
            "El agente empieza de cero. Solo verá el texto importado si envías el adjunto."
        }
        "The agent waits for your approval" => "El agente espera tu aprobación",
        "The agent" => "El agente",
        "The agent's call failed." => "La llamada del agente falló.",
        "The app is signed out now and can't connect again until it pairs anew." => {
            "Se cerrará la sesión de la aplicación. Tendrás que volver a vincularla para conectarte."
        }
        "The branch has diverged from its upstream. Rebase or merge first." => {
            "La rama y su rama remota han divergido. Primero haz un rebase o una fusión."
        }
        "The branch has no commits for a pull request." => {
            "La rama no tiene commits para una solicitud de cambio."
        }
        "The branch is behind its upstream. Pull first." => {
            "La rama está por detrás de la remota. Primero descarga los cambios."
        }
        "The branch is up to date." => "La rama está al día.",
        "The browser didn't open. Copy the address instead." => {
            "No se abrió el navegador. Copia la dirección."
        }
        "The catalog shows once it answers." => "El catálogo aparecerá cuando responda.",
        "The check didn't run" => "No se ejecutó la comprobación",
        "The construct copies its databases at about 3:00 each night, while it keeps running." => {
            "El constructo copia sus bases de datos hacia las 3:00 sin dejar de funcionar."
        }
        "The construct hasn't answered" => "El constructo no ha respondido",
        "The construct holds your projects, threads and keys. Every other machine you add runs threads for it." => {
            "El constructo guarda los proyectos, hilos y claves. Los demás equipos ejecutan hilos para él."
        }
        "The construct keeps it and gives it to every machine you add." => {
            "El constructo la guarda y la comparte con cada equipo que añadas."
        }
        "The secret that holds its password in the construct’s vault (ftll secret set NAME). The value never shows here." => {
            "Secreto del constructo que contiene la contraseña (ftll secret set NOMBRE). Aquí no se muestra su valor."
        }
        "The construct" => "El constructo",
        "The construct, the agent check, your setup, tools, a project and other machines." => {
            "El constructo, la verificación del agente, tus ajustes, herramientas, un proyecto y otros equipos."
        }
        "The editor a file's Open in button uses, where its machine has it. Otherwise the last one you picked." => {
            "Editor que se usa al pulsar Abrir en si está disponible en el equipo. Si no, se usa el último que elegiste."
        }
        "The file reader isn't available." => "El lector de archivos no está disponible.",
        "The files are already as they were before this turn." => {
            "Los archivos ya están como antes de este turno."
        }
        "The full agent session came with you." => "Se trasladó la sesión completa del agente.",
        "The first is taken tonight, or now." => {
            "La primera copia se hará esta noche o puedes hacerla ahora."
        }
        "The first writes everything to one file, its secrets sealed with a passphrase. Run the second on the new machine." => {
            "El primer comando guarda todo en un archivo y cifra los secretos con una contraseña. Ejecuta el segundo en el equipo nuevo."
        }
        "The guide didn’t match this diff. Refresh the pull request." => {
            "La guía no corresponde a estos cambios. Actualiza la solicitud de cambio."
        }
        "The image's bytes didn't decode." => "No se pudieron decodificar los datos de la imagen.",
        "The keybindings file should be a list of rules." => {
            "El archivo de atajos debe ser una lista de reglas."
        }
        "The least busy machine that has the project" => "El equipo menos ocupado que tenga el proyecto",
        "The linked thread already has a draft. Your draft is unchanged." => {
            "El hilo del enlace ya tiene un borrador. Se conservará el tuyo."
        }
        "The machine answered something FTLL doesn't know." => "FTLL no reconoce la respuesta del equipo.",
        "The machine's default" => "El predeterminado del equipo",
        "The model a new thread starts with. Unset, each machine's OpenCode picks its own." => {
            "Modelo inicial de los hilos. Sin establecer, OpenCode lo elige en cada equipo."
        }
        "The model providers each machine's OpenCode can use, and their models." => {
            "Proveedores y modelos disponibles en OpenCode en cada equipo."
        }
        "The orchestrator breaks the goal into tasks here as it plans, and workers claim them. Ask it for a plan in the chat." => {
            "El orquestador divide el objetivo en tareas y los agentes las asumen aquí. Pídele un plan en el chat."
        }
        "The orchestrator's chat opens once a machine with this project is online." => {
            "El chat del orquestador se abrirá cuando se conecte un equipo con este proyecto."
        }
        "The orchestrator's own rules" => "Reglas del orquestador",
        "The picture couldn't be decoded." => "No se pudo decodificar la imagen.",
        "The project list hasn’t arrived. FTLL will keep trying." => {
            "Aún no se ha recibido la lista de proyectos. FTLL seguirá intentándolo."
        }
        "The project whose swarm receives mentions and replies." => {
            "Proyecto cuyo enjambre recibe menciones y respuestas."
        }
        "The project's default" => "El predeterminado del proyecto",
        "The run failed" => "La ejecución falló",
        "The same update sent again within this many minutes doesn't notify again. 0 keeps every one." => {
            "Los avisos repetidos en estos minutos se silencian. Con 0 se muestran todos."
        }
        "The server's default model" => "Modelo predeterminado del servidor",
        "The sign-in ran out of time or was cancelled." => {
            "Se agotó el tiempo o se canceló el inicio de sesión."
        }
        "The start of every branch FTLL makes for a thread's worktree." => {
            "Inicio del nombre de cada rama que crea FTLL para el árbol de trabajo de un hilo."
        }
        "The swarm waits on you" => "El enjambre espera tu respuesta",
        "The thread and its OpenCode session are deleted. This can't be undone." => {
            "Se eliminarán el hilo y su sesión de OpenCode. Esta acción no se puede deshacer."
        }
        "The thread that published this is gone, so its checkout can't be opened." => {
            "El hilo que publicó esto ya no existe. No se puede abrir su copia de trabajo."
        }
        "The text model is writing a message" => "El modelo de texto está redactando un mensaje",
        "The timezone quiet hours keep, as Europe/Berlin. Empty, the construct's own." => {
            "Zona horaria del silencio, como Europe/Madrid. En blanco se usa la del constructo."
        }
        "The worktree has uncommitted changes" => "Hay cambios sin confirmar en el árbol de trabajo",
        "Their delegates" => "Sus delegados",
        "Theme and motion" => "Tema y movimiento",
        "Theme" => "Tema",
        "Then" => "Después",
        "There are no changes to commit." => "No hay cambios que confirmar.",
        "There are no commits to push." => "No hay commits que subir.",
        "These come from the repository. They run once you trust this folder; Run asks." => {
            "Estos scripts vienen del repositorio. Al ejecutarlos se te pedirá que confíes en esta carpeta."
        }
        "They are" => "Son",
        "They match, let it in" => "Coinciden, permitir acceso",
        "Thinking…" => "Pensando…",
        "This Mac only" => "Solo este Mac",
        "This Mac only, until you add a machine" => "Solo este Mac, hasta que añadas otro equipo",
        "This app can't install the ftll command from here." => {
            "Esta aplicación no puede instalar el comando ftll desde aquí."
        }
        "This app can't reach another construct from here." => {
            "La aplicación no puede acceder a otro constructo desde aquí."
        }
        "This app can't update itself." => "Esta aplicación no puede actualizarse sola.",
        "This app has no data folder to keep the pairing in." => {
            "La aplicación no tiene una carpeta de datos para guardar la vinculación."
        }
        "This app is waiting for its construct to answer." => {
            "La aplicación espera una respuesta del constructo."
        }
        "This app" => "Esta aplicación",
        "This app, the construct it talks to, and where each setting is kept." => {
            "Esta aplicación, su constructo y dónde se guarda cada ajuste."
        }
        "This branch has no changes from its base." => "La rama no tiene cambios respecto a su base.",
        "This changed since you opened it. Reading the other version…" => {
            "Cambió desde que lo abriste. Leyendo la otra versión…"
        }
        "This changed somewhere else first. It shows as it is now." => {
            "Esto cambió antes en otro lugar. Se muestra la versión actual."
        }
        "This construct doesn't have the linked project." => {
            "Este constructo no tiene el proyecto del enlace."
        }
        "This diff has no files." => "No hay archivos en esta comparación.",
        "This draft is too long for a link" => "El borrador es demasiado largo para un enlace",
        "This file changed since you opened it. Copy your edit, cancel, and edit it again." => {
            "Este archivo ha cambiado desde que lo abriste. Copia tus cambios, cancela y vuelve a editarlo."
        }
        "This file isn't text, so it can't be shown here. Open it in an editor instead." => {
            "Este archivo no es de texto. Ábrelo en un editor."
        }
        "This folder's OpenCode config is off." => {
            "La configuración de OpenCode de esta carpeta está desactivada."
        }
        "This folder's OpenCode config runs." => "Se usa la configuración de OpenCode de esta carpeta.",
        "This image could not be shown." => "No se pudo mostrar la imagen.",
        "This image couldn't be decoded." => "No se pudo decodificar la imagen.",
        "This is the base branch. Make a branch for the work first." => {
            "Esta es la rama base. Crea otra rama para trabajar."
        }
        "This keeps going on the construct if you close the sheet." => {
            "Si cierras este panel, el proceso continuará en el constructo."
        }
        "This link has an invalid project name." => "El nombre del proyecto del enlace no es válido.",
        "This link repeats a prompt or project." => "El enlace repite un mensaje o proyecto.",
        "This link works only on the construct." => "Este enlace solo funciona en el constructo.",
        "This machine" => "Este equipo",
        "This message started no turn whose files can go back" => {
            "Este mensaje no inició un turno con archivos que se puedan restaurar"
        }
        "This project already has a view with that name." => {
            "Ya hay una vista con este nombre en el proyecto."
        }
        "This project has no skills" => "Este proyecto no tiene habilidades",
        "This prompt contains unsupported control characters." => {
            "El mensaje contiene caracteres de control no admitidos."
        }
        "This provider has no sign-in FTLL can start. Paste a key instead." => {
            "FTLL no puede iniciar sesión con este proveedor. Pega una clave."
        }
        "This reference names nothing." => "Esta referencia no tiene destino.",
        "This repository has no ftll.json. Add one at its root to name scripts; FTLL reads T3 Code's t3.json too." => {
            "Este repositorio no tiene ftll.json. Añádelo en la raíz para definir scripts. FTLL también lee t3.json de T3 Code."
        }
        "This repository has no remote to push to." => {
            "El repositorio no tiene un remoto al que subir cambios."
        }
        "This session has no goal command available." => "Esta sesión no tiene un comando de objetivo.",
        "This thread can't be forked for a side chat." => {
            "Este hilo no admite bifurcaciones para chats paralelos."
        }
        "This thread has no finished turn to restore" => {
            "Este hilo no tiene turnos finalizados que se puedan restaurar"
        }
        "This thread has no restore to undo" => "No hay restauraciones que deshacer en este hilo",
        "This thread is no longer available." => "Este hilo ya no está disponible.",
        "This conversation predates saved agent sessions." => {
            "Esta conversación es anterior al guardado de sesiones del agente."
        }
        "This thread" => "Este hilo",
        "This thread's files open here." => "Aquí se abren los archivos de este hilo.",
        "This thread's folder is empty." => "La carpeta de este hilo está vacía.",
        "This thread's folder isn't in a git repository, so there is nothing to diff." => {
            "La carpeta de este hilo no está en un repositorio Git. No hay nada que comparar."
        }
        "This turn changed no files." => "Este turno no modificó archivos.",
        "This turn has no reply to copy" => "Este turno no tiene una respuesta que copiar",
        "This turn has no reply to read" => "Este turno no tiene una respuesta que leer",
        "Thought" => "Razonamiento",
        "Thread ID" => "ID del hilo",
        "Thread actions" => "Acciones del hilo",
        "Thread details" => "Detalles del hilo",
        "Thread title" => "Título del hilo",
        "Threads whose agent is working gather at the top, and go back to their project when they finish, fail or need you. Grouped by project only." => {
            "Los hilos activos se agrupan arriba y vuelven al proyecto al terminar, fallar o necesitar tu atención. Solo al agrupar por proyecto."
        }
        "Threads work in the folder itself, on whatever is checked out." => {
            "Los hilos trabajan en la propia carpeta con la rama activa."
        }
        "Threads" => "Hilos",
        "Thu" => "jue",
        "Tidying" => "Organización",
        "Time zone" => "Zona horaria",
        "Time" => "Hora",
        "Timezone" => "Zona horaria",
        "Title" => "Título",
        "To do" => "Pendientes",
        "To know about" => "Avisos",
        "Today" => "Hoy",
        "Toggle next prompt suggestions (uses model quota)" => {
            "Activar o desactivar sugerencias (consume cuota del modelo)"
        }
        "Toggle the panel, ⌘D" => "Mostrar u ocultar el panel, ⌘D",
        "Token counts and estimated API costs for finished runs across your machines." => {
            "Tokens consumidos y coste estimado de las ejecuciones finalizadas en tus equipos."
        }
        "Tomorrow" => "Mañana",
        "Too large to show here" => "Demasiado grande para mostrarlo aquí",
        "Tool calls" => "Llamadas a herramientas",
        "Tools stay per machine" => "Cada equipo conserva sus herramientas",
        "Tools" => "Herramientas",
        "Tools: not set up" => "Herramientas sin configurar",
        "Topics" => "Temas",
        "Transcript" => "Conversación",
        "Treat repeats as one for" => "Agrupar avisos repetidos durante",
        "Tries each" => "Intentos por agente",
        "Trust it for new threads" => "Confiar en ella para hilos nuevos",
        "Trust this folder" => "Confiar en esta carpeta",
        "Try 2h, 9am, tomorrow 9am, friday 17:00 or 2026-12-24." => {
            "Prueba con 2h, 9am, tomorrow 9am, friday 17:00 o 2026-12-24."
        }
        "Try again" => "Reintentar",
        "Tue" => "mar",
        "Turn into project" => "Convertir en proyecto",
        "Turn" => "Turno",
        "Turned off" => "Desactivados",
        "Turned on, 1 model" => "Activado, 1 modelo",
        "Turned on, needs signing in again" => "Activado, vuelve a iniciar sesión",
        "Turned on, not signed in" => "Activado, sin sesión",
        "Turns" => "Turnos",
        "Type to narrow the list" => "Escribe para filtrar la lista",
        "Type to search the workspace" => "Escribe para buscar en el espacio de trabajo",
        "Type when it should wake." => "Indica cuándo se debe reactivar.",
        "Type your answer" => "Escribe tu respuesta",
        "US dollars per million tokens. Output includes reasoning." => {
            "Dólares por millón de tokens. La salida incluye el razonamiento."
        }
        "Unarchive project" => "Desarchivar proyecto",
        "Unarchive" => "Desarchivar",
        "Unarchived" => "Desarchivado",
        "Unavailable swarm" => "Enjambre no disponible",
        "Unbind the other" => "Quitar el otro atajo",
        "Uncommitted" => "Sin confirmar",
        "Under their projects, or by when they last moved." => {
            "Por proyecto o por fecha de la última actividad."
        }
        "Under" => "Propietario",
        "Undo last sidebar change" => "Deshacer último cambio en la barra lateral",
        "Undo restore" => "Deshacer restauración",
        "Undo the last restore" => "Deshacer la última restauración",
        "Undo" => "Deshacer",
        "Ungroup" => "Desagrupar",
        "Unified" => "Unificada",
        "Unlink" => "Desvincular",
        "Unpin project" => "Desfijar proyecto",
        "Unpin" => "Desfijar",
        "Unpinned" => "Desfijado",
        "Unread from your swarms" => "Sin leer de tus enjambres",
        "Unsettle" => "Reabrir",
        "Until I wake it" => "Hasta que lo reactive",
        "Until" => "Hasta",
        "Update" => "Actualizar",
        "Updated" => "Actualizados",
        "Updating reviewers" => "Actualizando revisores",
        "Updating" => "Actualizando",
        "Usage data" => "Datos de uso",
        "Usage" => "Uso",
        "Use Executor (recommended)" => "Usar Executor (recomendado)",
        "Use a name of 1 to 80 characters." => "Usa un nombre de 1 a 80 caracteres.",
        "Use current filters" => "Usar filtros actuales",
        "Use letters or digits in the project's name." => "Usa letras o números en el nombre del proyecto.",
        "Use reported cost" => "Usar coste indicado",
        "Use suggested prompt, Tab" => "Usar la sugerencia, Tab",
        "Use the dark appearance" => "Usar tema oscuro",
        "Use the light appearance" => "Usar tema claro",
        "Use the construct on this machine" => "Usar el constructo de este equipo",
        "Used" => "Usó",
        "User" => "Usuario",
        "Using" => "Usando",
        "VS Code" => "VS Code",
        "View name" => "Nombre de la vista",
        "View" => "Ver",
        "Visibility" => "Visibilidad",
        "Wait for the current import to finish." => "Espera a que termine la importación actual.",
        "Wait for the current move to finish." => "Espera a que termine el traslado actual.",
        "Wait for the current turn or finish editing first." => {
            "Espera a que termine el turno o acaba de editar."
        }
        "Wait for the files to be read, then submit." => "Espera a que se lean los archivos antes de enviar.",
        "Wait for this reply to finish before starting a side chat." => {
            "Espera a que termine la respuesta para iniciar un chat paralelo."
        }
        "Wait until the attached files are read, then send." => {
            "Espera a que se lean los archivos adjuntos antes de enviar."
        }
        "Waiting for a machine to join" => "Esperando a que se conecte un equipo",
        "Waiting for the agent to finish its own work." => "El agente aún está trabajando.",
        "Loading machines" => "Cargando equipos",
        "Add your first machine" => "Añade tu primer equipo",
        "No machines yet" => "Todavía no hay equipos",
        "Loading machines…" => "Cargando equipos…",
        "Waiting for the construct" => "Esperando al constructo",
        "Waiting for the project's machine." => "Esperando al equipo del proyecto.",
        "Waiting for you to finish in the browser" => "Esperando a que termines en el navegador",
        "Waiting for you" => "Pendiente de ti",
        "Waiting on it" => "A la espera",
        "Waiting on you" => "Pendiente de ti",
        "Waiting on" => "A la espera de",
        "Waits for an answer" => "Espera respuesta",
        "Waits for approval" => "Espera aprobación",
        "Waits on you" => "Pendiente de ti",
        "Wake now" => "Activar ahora",
        "Wake the swarm" => "Activar el enjambre",
        "Wake time" => "Hora de reactivación",
        "Wake" => "Reactivar",
        "Wakes" => "Activaciones",
        "Waking a worker to fold what came in into memory." => {
            "Activando un agente para incorporar las novedades a la memoria."
        }
        "Wants to" => "Quiere",
        "Watch for the agent" => "Avisar al agente",
        "Web" => "Web",
        "Wed" => "mié",
        "What ftll doctor finds on each machine, and what FTLL sends anywhere." => {
            "Resultados de ftll doctor por equipo y datos que envía FTLL."
        }
        "What it's for" => "Objetivo",
        "What the commit does" => "Qué hace este commit",
        "What the new thread should do. What fired it follows." => {
            "Qué debe hacer el hilo nuevo. Se añadirá el motivo de la activación."
        }
        "What the swarm should look at" => "Qué debe examinar el enjambre",
        "What to say" => "Mensaje",
        "What you ask the swarm for is kept here as R-1, R-2 and so on, in its notes, until you close it. Agents can't close one." => {
            "Las solicitudes al enjambre se guardan en sus notas como R-1, R-2 y así sucesivamente hasta que tú las cierres. Los agentes no pueden cerrarlas."
        }
        "When FTLL starts and before it makes a worktree, fast-forward a project's default branch from its upstream, only when it has no commits or changes of its own." => {
            "Al iniciar FTLL y antes de crear un árbol de trabajo, actualiza la rama predeterminada por avance rápido si no tiene cambios ni commits propios."
        }
        "When FTLL tells you about what waits on you. The Inbox always keeps everything." => {
            "Cuándo te avisa FTLL de lo que requiere tu atención. La bandeja conserva todo."
        }
        "When an agent publishes a plan, a report, a screenshot or a reference to code, it shows here, with every version kept and a place for your comments." => {
            "Aquí verás los planes, informes, capturas de pantalla y referencias al código que publiquen los agentes. Puedes consultar cada versión y añadir comentarios."
        }
        "When it fires" => "Cuándo se activa",
        "When quiet hours start, as 22:00." => "Inicio del horario de silencio, por ejemplo 22:00.",
        "When they end, as 07:00." => "Fin del horario de silencio, por ejemplo 07:00.",
        "When" => "Cuándo",
        "Where is the code?" => "¿Dónde está el código?",
        "Where new threads work." => "Dónde trabajan los hilos nuevos.",
        "Where settings live" => "Dónde se guardan los ajustes",
        "Where should it run?" => "¿Dónde se ejecutará?",
        "Where they live" => "Ubicación",
        "Where this thread runs" => "Dónde se ejecuta este hilo",
        "While notifications were paused" => "Mientras las notificaciones estaban en pausa",
        "While you were away" => "Durante tu ausencia",
        "Who can reach this construct" => "Quién puede acceder a este constructo",
        "Window" => "Ventana",
        "With an API key" => "Con una clave de API",
        "Without its config, agents still get the project's AGENTS.md. Subagents get it shortly after they start." => {
            "Los agentes siguen recibiendo el archivo AGENTS.md del proyecto. Los subagentes lo reciben poco después de iniciarse."
        }
        "Woke" => "Se activó",
        "Woken" => "Reactivado",
        "Work on a pull request" => "Trabajar en una solicitud de cambio",
        "Work" => "Trabajo",
        "Work, Personal" => "Trabajo, Personal",
        "Worked" => "Trabajó",
        "Working section" => "Sección En curso",
        "Working" => "En curso",
        "Works once, for less than a minute more." => "Un solo uso. Queda menos de un minuto.",
        "Works once, for the next minute." => "Un solo uso durante el próximo minuto.",
        "Workspace ID" => "ID del espacio de trabajo",
        "Workspace" => "Espacio de trabajo",
        "Worktree" => "Árbol de trabajo",
        "Worktrees" => "Árboles de trabajo",
        "Write a prompt first, then copy its link" => "Escribe un mensaje antes de copiar su enlace",
        "Write a text-only prompt to compare models in separate worktrees." => {
            "Escribe solo texto para comparar modelos en árboles de trabajo distintos."
        }
        "Write again" => "Volver a redactar",
        "Write guide sends excerpts from up to 20 files to the text model for a reading order and review questions." => {
            "Al pulsar Escribir guía, se envían fragmentos de hasta 20 archivos al modelo de texto para que sugiera un orden de lectura y preguntas de revisión."
        }
        "Write guide" => "Escribir guía",
        "Writes thread titles, conversation summaries, commit messages and pull requests. Unset, titles and summaries use OpenCode's choice, and commit and pull request text a small model of the thread's provider (one named haiku, mini, flash or small), else the thread's own model." => {
            "Redacta títulos, resúmenes, commits y solicitudes de cambio. Sin definir, OpenCode elige cómo titular y resumir. Para Git se usa un modelo pequeño del proveedor del hilo si lo hay, o el modelo del hilo."
        }
        "Writing guide…" => "Escribiendo guía…",
        "Writing" => "Escribiendo",
        "Yesterday" => "Ayer",
        "You can repeat setup in Settings." => "Puedes volver a configurar la aplicación en Ajustes.",
        "You have no open issues here." => "No tienes incidencias abiertas aquí.",
        "You have no open pull requests here." => "No tienes solicitudes de cambio abiertas aquí.",
        "You stopped this response" => "Detuviste esta respuesta",
        "You" => "Tú",
        "Your agents, wherever they run." => "Tus agentes, dondequiera que trabajen.",
        "Your code" => "Tu código",
        "Your current draft will stay open. Finish it before importing if you want to attach this conversation." => {
            "El borrador actual seguirá abierto. Termínalo antes de importar si quieres adjuntar esta conversación."
        }
        "Your providers" => "Tus proveedores",
        "Your requests" => "Tus solicitudes",
        "Your setup is here" => "Ya tienes tu configuración",
        "Your setup" => "Tu configuración",
        "Zed" => "Zed",
        "[ 1 item ]" => "[ 1 elemento ]",
        "a captain" => "un capitán",
        "a dream" => "un sueño",
        "a machine" => "un equipo",
        "account" => "cuenta",
        "accounts" => "cuentas",
        "added" => "añadido",
        "after a quiet spell" => "tras un periodo de inactividad",
        "agent" => "agente",
        "agents" => "agentes",
        "an agent" => "un agente",
        "an app" => "una aplicación",
        "approved" => "aprobó",
        "assistant" => "asistente",
        "back soon" => "vuelve pronto",
        "blocked" => "bloqueada",
        "brought back" => "recuperado",
        "canceled" => "cancelado",
        "cancelled" => "cancelado",
        "changed" => "modificado",
        "closed" => "cerrada",
        "commands" => "comandos",
        "comment" => "comentario",
        "commented" => "comentó",
        "comments" => "comentarios",
        "current" => "actual",
        "day" => "día",
        "days" => "días",
        "dec 24" => "dic 24",
        "decided" => "resueltos",
        "deleted" => "eliminado",
        "didn't reach it" => "sin entregar",
        "done" => "terminado",
        "draft" => "borrador",
        "edits" => "cambios",
        "endpoint" => "servidor",
        "error" => "error",
        "event" => "evento",
        "events" => "eventos",
        "everywhere" => "todos los equipos",
        "failed" => "error",
        "fast-forward only" => "solo avance rápido",
        "file is" => "archivo es",
        "file" => "archivo",
        "files are" => "archivos son",
        "files" => "archivos",
        "fine" => "correcto",
        "finished" => "finalizados",
        "firing" => "en ejecución",
        "for you" => "para ti",
        "fork" => "bifurcación",
        "fresh session" => "sesión nueva",
        "friday 17:00" => "viernes 17:00",
        "ftll-store, ftll-link, ftll-mcp: with its tests" => {
            "ftll-store, ftll-link, ftll-mcp: con sus pruebas"
        }
        "going to the machines" => "enviando a los equipos",
        "habit" => "hábito",
        "habits" => "hábitos",
        "has a question" => "tiene una pregunta",
        "has it" => "recibida",
        "hide them" => "ocultar",
        "high" => "alta",
        "hours" => "horas",
        "idle" => "inactivo",
        "in progress" => "en curso",
        "in review" => "en revisión",
        "in the last 24 hours" => "en las últimas 24 horas",
        "in the rules" => "en las reglas",
        "interrupted" => "interrumpido",
        "item" => "elemento",
        "items" => "elementos",
        "its thread" => "su hilo",
        "journal and activity" => "diario y actividad",
        "just now" => "ahora mismo",
        "last hour" => "última hora",
        "last run failed" => "la última ejecución falló",
        "last run went" => "última ejecución",
        "later turn" => "turno posterior",
        "later turns" => "turnos posteriores",
        "login expires soon" => "la sesión caduca pronto",
        "low" => "baja",
        "merged" => "integrada",
        "message" => "mensaje",
        "messages" => "mensajes",
        "minutes" => "minutos",
        "moved" => "movido",
        "needs approval" => "requiere aprobación",
        "needs input" => "requiere una respuesta",
        "needs signing in" => "requiere iniciar sesión",
        "new entries" => "entradas nuevas",
        "new entry" => "entrada nueva",
        "nightly" => "por la noche",
        "no answer" => "sin respuesta",
        "no retries" => "sin reintentos",
        "normal" => "normal",
        "not fired yet" => "aún no se ha activado",
        "nothing new" => "sin novedades",
        "now" => "ahora",
        "of an unknown version" => "de versión desconocida",
        "offline" => "sin conexión",
        "on its way" => "en camino",
        "on probation" => "a prueba",
        "online" => "en línea",
        "open task" => "tarea abierta",
        "open tasks" => "tareas abiertas",
        "open" => "abierta",
        "outdated" => "desactualizado",
        "paused" => "en pausa",
        "pick any" => "elige las que quieras",
        "pictures can't be shown here" => "no se pueden mostrar imágenes aquí",
        "posts" => "publicaciones",
        "project" => "proyecto",
        "projects" => "proyectos",
        "proposed merging" => "propuso integrar",
        "pruned, untouched too long" => "retirado por inactividad",
        "queue" => "poner en cola",
        "queued" => "en cola",
        "reading" => "leyendo",
        "ready" => "listo",
        "refused by the provider" => "el proveedor la rechazó",
        "remote" => "remota",
        "removed" => "eliminado",
        "renamed" => "renombrado",
        "requested changes" => "solicitó cambios",
        "resumes at its limit's reset" => "se reanudará al restablecerse el límite",
        "reviewed" => "revisó",
        "rewriting" => "reescribiendo",
        "run by FTLL" => "ejecutado por FTLL",
        "run" => "ejecución",
        "running" => "en curso",
        "runs" => "ejecuciones",
        "scheduled" => "programada",
        "seconds" => "segundos",
        "secret" => "secreto",
        "secrets" => "secretos",
        "show them" => "mostrar",
        "since the session was cleared" => "desde que se limpió la sesión",
        "starting" => "iniciando",
        "starts a batch from the webhook's items" => "inicia un lote con los elementos del webhook",
        "starts a batch of 1" => "inicia un lote de 1",
        "starts a thread" => "inicia un hilo",
        "steer" => "orientar",
        "step" => "paso",
        "steps" => "pasos",
        "stopped" => "detenido",
        "subagent" => "subagente",
        "subscription" => "suscripción",
        "task" => "tarea",
        "tasks on its Board" => "tareas del tablero",
        "tasks" => "tareas",
        "the construct answered something else" => "el constructo respondió otra cosa",
        "the construct" => "el constructo",
        "the machine running the construct" => "el equipo del constructo",
        "the connection closed" => "se cerró la conexión",
        "the default" => "el valor predeterminado",
        "the level below" => "el nivel inferior",
        "the orchestrator" => "el orquestador",
        "the repository" => "el repositorio",
        "thing" => "elemento",
        "things" => "elementos",
        "this Mac" => "este Mac",
        "this construct" => "este constructo",
        "this connection can't fetch pictures" => "esta conexión no permite descargar imágenes",
        "this machine" => "este equipo",
        "this machine's GitHub account" => "la cuenta de GitHub de este equipo",
        "this project" => "este proyecto",
        "this thread" => "este hilo",
        "thread" => "hilo",
        "threads" => "hilos",
        "to do" => "pendiente",
        "to know about" => "avisos",
        "tomorrow 9am" => "mañana 9am",
        "under a minute" => "menos de un minuto",
        "unread" => "sin leer",
        "until woken" => "hasta que se reactive",
        "urgent" => "urgente",
        "waiting on you" => "pendiente de ti",
        "waiting" => "en espera",
        "waits on you" => "requiere tu atención",
        "waits on your grant" => "espera tu permiso",
        "wake" => "activación",
        "wakes a named swarm" => "activa un enjambre con nombre",
        "wakes it next" => "lo activará después",
        "wakes the swarm" => "activa el enjambre",
        "wakes" => "activaciones",
        "waking it" => "activando",
        "wants approval" => "pide aprobación",
        "wants to merge" => "quiere integrar",
        "with the orchestrator" => "con el orquestador",
        "working" => "en curso",
        "worktree" => "árbol de trabajo",
        "you asked" => "a petición tuya",
        "your edits" => "tus cambios",
        "yours" => "tuyo",
        "{ 1 key }" => "{ 1 clave }",
        "{key} becomes each item's name. Write an item as name: text to fill {input}." => {
            "{key} se sustituye por el nombre de cada elemento. Escribe nombre: texto para rellenar {input}."
        }
        "more" => "Aumentar",
        "less" => "Reducir",
        "backups" => "copias de seguridad",
        "min" => "min",
        "1 hour" => "1 hora",
        "4 hours" => "4 horas",
        "1 day" => "1 día",
        "24 hours" => "24 horas",
        "7 days" => "7 días",
        "30 days" => "30 días",
        "90 days" => "90 días",
        "Information" => "Información",
        "OpenCode stopped before it finished" => "OpenCode se detuvo antes de terminar",
        "FTLL restarts OpenCode automatically. Check the work so far, then ask the agent to continue." => {
            "FTLL reinicia OpenCode automáticamente. Revisa el trabajo hecho y pide al agente que continúe."
        }
        "Write a follow-up" => "Escribir otro mensaje",
        "The provider refused access" => "El proveedor denegó el acceso",
        "Sign in again in Accounts." => "Vuelve a iniciar sesión en Cuentas.",
        "Check the provider’s API key in Accounts." => {
            "Comprueba la clave de API del proveedor en Cuentas."
        }
        "Open Accounts" => "Abrir Cuentas",
        "Cancel resume" => "Cancelar reanudación",
        "Your agent can continue when the limit resets." => {
            "El agente podrá continuar cuando se restablezca el límite."
        }
        "Try again later or choose a model from another provider." => {
            "Vuelve a intentarlo más tarde o elige un modelo de otro proveedor."
        }
        "Choose model" => "Elegir modelo",
        "Usage limit reached" => "Se alcanzó el límite de uso",
        "Hide details" => "Ocultar detalles",
        "Show details" => "Mostrar detalles",
        "Paused at usage limit" => "En pausa por límite de uso",
        "paused at usage limit" => "en pausa por límite de uso",
        "Use a single line of 1 to 100 characters." => "Usa una sola línea de 1 a 100 caracteres.",
        _ => return None,
    })
}
