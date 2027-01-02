# Guía paso a paso: de dos vídeos de cámara al minimapa

Esta guía te lleva de «tengo un vídeo panorámico» a «tengo un vídeo del minimapa». Sigue los siete pasos de la interfaz. La primera vez necesitarás unos 30 minutos; en los partidos siguientes, unos minutos de clics más el tiempo de cálculo.

<p><img src="media/demo-pip.webp" alt="Resultado" width="58%"> <img src="media/demo-minimap.webp" alt="Resultado" width="40%"></p>

**Así queda el resultado:** los primeros ocho segundos de un vídeo de prueba animado (gatos rojos contra suricatas azules). A la izquierda el vídeo de control con recuadros y el minimapa insertado, a la derecha el minimapa solo. En vídeo: [vídeo de control (MP4)](media/demo-pip.mp4) · [minimapa (MP4)](media/demo-minimap.mp4). Todas las imágenes de esta guía salen de este proyecto de prueba.

**Qué necesitas**

* El programa instalado, ver [Instalación](#instalación) más abajo.
* Un **vídeo panorámico de todo el campo** – la imagen cosida por Reco, **no** el encuadre dirigido por IA. Si solo tienes un vídeo izquierdo y otro derecho, únelos antes con Reco. Para el minimapa basta una exportación a 1920×1080; para los dorsales hace falta una mayor (ver el paso 4).
* Un **modelo de detección**: no hace falta traerlo. Sin uno propio, el programa usa el modelo general de **Reco camera** (se descarga una vez en el paso 1, 10,4 MB). Un modelo entrenado en **Reco Trainer** para tu deporte es más preciso, sobre todo con el balón (carpeta con `runtime.json`, `model-card.json` y un archivo `.onnx`).
* Opcional: los dorsales de ambas plantillas, si quieres verlos sobre los puntos.

Iniciar la interfaz:

```bash
reco-minimap ui
```

El navegador abre `http://127.0.0.1:8788/`. Arriba a la derecha eliges el idioma (Deutsch · English · Français · Español); los mensajes del programa en el registro siguen esa elección. Arriba está también la **carpeta del proyecto** – ahí se guarda todo lo de un pabellón o una temporada. Por defecto es `~/reco-minimap-projekte/standard`; con *Examinar …* eliges otra.

> Consejo: usa una carpeta de proyecto por pabellón y posición de cámara. La calibración depende de dónde esté la cámara.

## Instalación

| | |
|---|---|
| Rust | cadena de herramientas estable (compilado y probado con la **1.91**) |
| ffmpeg + ffprobe | en tu `PATH` (`brew install ffmpeg`) |
| ONNX Runtime | biblioteca compartida **1.24 o posterior** |
| Un modelo de detección | por defecto: el modelo de Reco camera (la interfaz lo descarga en el paso 1); mejor: una exportación RF-DETR de Reco Trainer para tu deporte |

**macOS**

```bash
brew install ffmpeg
python3 -m venv ~/ortvenv
~/ortvenv/bin/pip install onnxruntime
find ~/ortvenv -name "libonnxruntime*.dylib"
export ORT_DYLIB_PATH="<la ruta mostrada>"
cargo install --path . --features tools,coreml
```

La biblioteca del paquete de Python incluye CoreML; la de Homebrew no. Añade la línea `export ORT_DYLIB_PATH=…` a `~/.zshrc` para que siga valiendo en ventanas nuevas del terminal.

**Linux**

```bash
sudo apt install ffmpeg
python3 -m venv ~/ortvenv && ~/ortvenv/bin/pip install onnxruntime
export ORT_DYLIB_PATH=$(find ~/ortvenv -name "libonnxruntime.so*" | head -1)
cargo install --path . --features tools
```

Probado en macOS (Apple Silicon); las pruebas se ejecutan en Linux; Windows no está probado.

## Cómo está pensado el uso

El trabajo tiene dos partes: **configurar una vez** y luego **procesar cada partido**.

**Una vez por pabellón y posición de cámara** (pasos 1 a 3)

1. Elegir el deporte y fijar el modelo: el modelo predeterminado de Reco camera o uno importado de Reco Trainer.
2. Elegir un vídeo panorámico de ese pabellón.
3. Calibrar: hacer clic en los puntos del campo, medir el tamaño de los jugadores, fijar los colores de camiseta.

El resultado queda en la carpeta del proyecto (`court.json`, `scales.json`, `teams.json`) y sigue valiendo mientras la cámara esté en el mismo sitio y el panorama se exporte igual. Si cambia alguna de las dos cosas, repite el paso 3.

**En cada partido** (pasos 2, 3c, 4 y 6)

1. Elegir el vídeo nuevo (paso 2).
2. Detectar de nuevo los colores de camiseta, o ponerlos a mano, si juegan otros equipos (paso 3c).
3. Hacer una **prueba corta** de 20 a 60 segundos con el vídeo de comprobación y verla (paso 4).
4. Si está bien, procesar el partido entero por segmentos.
5. Mirar las cifras del paso 6 si algo te resulta raro.

**Qué decide el programa y qué aportas tú**

* Encuentra jugadores, árbitros y balón, los sigue y mantiene un número fijo de puestos por equipo. Un jugador oculto permanece en su posición estimada en vez de desaparecer.
* Tú indicas dónde está el campo, qué colores llevan los equipos y qué tramo de tiempo procesar. Esas tres cosas deciden la calidad; todo lo demás tiene valores por defecto útiles.
* El vídeo de comprobación (*Panorama con recuadros y minimapa*) es tu herramienta de control. Míralo en el primer segmento antes de dejar que se procese un partido entero.

**Disposición.** A la izquierda están la carpeta del proyecto, el deporte y los siete pasos; a la derecha, el paso elegido. Arriba, **💬 Pistas** activa o desactiva las explicaciones que aparecen cuando el ratón se detiene sobre un botón; al lado eliges el idioma.

**Las operaciones largas** (procesar, tamaño de los jugadores, colores de camiseta, prueba del modelo, clips) tienen su propia ventana con barra de progreso, tiempo transcurrido y tiempo restante estimado. *–* la reduce a una pastilla abajo a la derecha; el trabajo sigue. *Cancelar* pregunta qué hacer con el resultado: **Detener y conservar** cierra bien los archivos – contienen todo hasta la parada y se reproducen con normalidad –, **Cancelar y borrar** elimina los archivos de este proceso.

**Al pie de la página** se puede desplegar el registro. Muestra cada comando que ejecuta la interfaz y su salida. Todo lo que hace la interfaz funciona también en la línea de comandos; algunos ajustes finos solo existen allí (`reco-minimap --help`).

**Las versiones nuevas** se anuncian arriba con un aviso azul, ver [Actualizar](#actualizar).

---

## Paso 1 · Deporte y modelo

1. **Elige el deporte.** La lista coincide con Reco Trainer. La línea gris de debajo muestra el tamaño del campo, los jugadores por equipo y los puestos de árbitro. Para un deporte que no esté en la lista, elige la entrada «otro deporte (campo rectangular)» e introduce largo, ancho, número de jugadores y de árbitros.
2. **Elige el modelo.** Si no eliges otro, el programa usa el **modelo de Reco camera** (*Reco camera (YOLO26n)*, marcado como *Predeterminado* y *todos los deportes*). Es el mismo modelo general con el que Reco camera dirige su cámara con IA: encuentra personas y balones en cualquier deporte sin entrenamiento, pero no conoce a los árbitros; el programa los reconoce por el color de la camiseta (paso 3c).
   * La primera vez aparece *Descargar modelo*: descarga el modelo una vez para todos los proyectos (10,4 MB) y comprueba la suma de comprobación.
   * Debajo, **Modelos de Reco Trainer para** tu deporte indica cuántos has importado y qué ofrece el hub de modelos de Reco Trainer para ese deporte. Si hay uno adecuado importado, un clic lo selecciona (*Usar …*). Un modelo entrenado para el deporte suele encontrar el balón y los árbitros mucho mejor.
   * La carga directa desde el hub llegará más adelante; mientras tanto, carga un modelo en Reco Trainer, expórtalo e impórtalo aquí.
3. **Importa el modelo.** Usa el botón de importar carpeta y elige la carpeta de Reco Trainer (o el botón de importar un archivo `.onnx` suelto). También puedes escribir una ruta e importarla.
   * El programa comprueba la suma de comprobación de los pesos. Que coincida es el objetivo; un archivo dañado se rechaza.
   * Muestra las clases (en los modelos de Reco Trainer p. ej. `ball, player, referee, ignore`, en el modelo predeterminado `person, sports ball`), el tamaño de entrada y el deporte para el que se entrenó el modelo. Si el modelo indica un deporte, se selecciona por ti. Si difiere de tu elección, aparece un aviso rojo.
4. **Comprueba el modelo** (necesita un vídeo del paso 2, así que puedes volver más tarde): el botón de comprobación ejecuta el modelo en unas cuantas imágenes y escribe un informe en el registro. Fíjate en:
   * *Jugadores por imagen (mediana)* cerca del número de jugadores en el campo (10 en baloncesto). Bastante menos significa que el modelo pasa por alto jugadores de ese tamaño – sigue igualmente, el paso 3 lo mejora.
   * El tiempo real por imagen. En un M4 Pro con CoreML son unos cientos de milisegundos.
   * Indica si se cumplen los supuestos sobre la salida del modelo («los recuadros están en 0..1», «la mayoría de las detecciones están en 'player'»).

![Paso 1](img/es/step1.webp)
*Paso 1: deporte elegido, modelo importado, suma de comprobación correcta.*

## Paso 2 · Vídeo

Elige el **vídeo panorámico** (*Examinar …* o pega la ruta). El programa lee tamaño, cadencia y duración y los muestra en verde, p. ej. `1920×1080, 25 imágenes/s, 20:00 min`. Un mensaje rojo significa que el archivo no se pudo leer – comprueba que `ffmpeg` esté instalado.

![Paso 2](img/es/step2.webp)
*Paso 2: el vídeo se ha leído; tamaño, fotogramas por segundo y duración aparecen en verde.*

## Paso 3 · Calibración

La calibración le enseña al programa dónde está el campo en la imagen. Aquí ocurren tres cosas, en este orden.

![El paso 3 de un vistazo](img/es/step3.webp)
*El paso 3 de un vistazo: calibración (15 puntos, error 0,30 m), tamaños de jugadores medidos y colores de las camisetas.*

### 3a · Calibrar el campo

1. Pon *Momento del vídeo* en un instante en que **se vea todo el campo** y no lo tapen personas (p. ej. un tiempo muerto o el calentamiento).
2. Haz clic en *Iniciar calibración*. La página de calibración se abre directamente en la interfaz con esa imagen (*Cerrar sin guardar* la abandona).
3. **Haz clic en los puntos en el orden de la lista de la derecha** (esquinas, línea central, centro, esquinas de las zonas …). La lista está en tu idioma.
   * «lejos» y «cerca» designan las dos líneas de banda (lejos = la más alejada de la cámara), «izquierda/derecha» como en la imagen.
   * Sobre la lista, un **pequeño campo visto desde arriba** muestra dónde está el punto que se pide: **parpadea en naranja**. Los puntos ya puestos están en verde, los pendientes en gris. En ese dibujo la cámara está abajo y «lejos» arriba.
   * No tienes que marcarlos todos. Los puntos que no se ven se saltan con la **barra espaciadora**.
   * Rueda del ratón = zoom, arrastrar = mover, **Retroceso** = quitar el último punto, **F** = imagen completa. La ventanita de arriba a la derecha amplía la zona bajo el cursor.
4. A partir del 4.º punto aparece un **campo verde** sobre la imagen y la página muestra el **error en metros**. Añade puntos hasta que las líneas verdes coincidan con las reales. Objetivo: **8 puntos o más, repartidos por todo el campo**, error **inferior a 0,5 m** (verde). Importa más que los puntos estén en sitios distintos que hacer clic con gran precisión.
5. Haz clic en *Guardar*. La interfaz muestra después p. ej. `15 puntos, error 0.21 m`.

![La página de calibración](img/es/calibration.webp)
*La página de calibración: nueve puntos colocados, las líneas verdes caen sobre el campo. En el pequeño esquema de la derecha parpadea el punto 10, el siguiente; la lupa de arriba muestra la zona bajo el puntero.*

> Un error de 0,00 m tras exactamente cuatro puntos no dice nada – cuatro puntos siempre encajan a la perfección. Juzga por las líneas verdes y usa más puntos.

Si tu pabellón no tiene medidas estándar, marca solo las cuatro esquinas (y el centro); los demás puntos suponen un campo estándar.

**Automático:** en lugar de marcar cada punto, la página puede buscar el campo sola. En *Automático*, marca **qué esquinas quedan fuera de la imagen** (en un panorama desde la banda, normalmente las dos cercanas) y pulsa *Buscar el campo automáticamente*. La página busca las líneas pintadas, coloca el campo sobre ellas (unos segundos; con ojo de pez también la distorsión) y pone los puntos encontrados. La indicación de las esquinas es importante: sin ella, un campo demasiado pequeño puede parecer encajar. Después revisa las líneas verdes; vuelve a poner a mano los puntos desviados; pulsar de nuevo afina desde los puntos actuales. *Mostrar líneas detectadas* colorea lo que la búsqueda cuenta como línea (funciona mejor con el campo vacío y líneas bien visibles).

**Objetivo:** se elige en la página de calibración (o antes, en el campo *Objetivo*). **Panorama (p. ej. Reco)** es para imágenes panorámicas anchas cuyas líneas rectas se curvan hacia los lados; viene preseleccionado en imágenes muy anchas. **Ojo de pez** es para una cámara con imagen curvada, p. ej. un campo completo. En ambos casos la página calcula también la curvatura a partir de tus puntos; necesita al menos 6, mejor 10 o más, repartidos hasta los bordes de la imagen. El procesamiento, los mosaicos y las estadísticas usan automáticamente la correspondencia corregida.

**Ajustar a las líneas:** si las líneas verdes están casi bien pero no exactas, *Ajustar a las líneas* las lleva a las líneas reales del campo justo al lado – unos pocos píxeles como mucho, para que no tire una línea de otro deporte – y mueve tus puntos con ellas. El mensaje indica qué parte de las líneas está sobre líneas detectadas antes y después. En pabellones con varios deportes elige antes el color de las líneas. ⌘Z lo deshace. Una calibración guardada también se puede afinar por comando: `reco-minimap court-snap video.mp4 --court court.json --out court.json`.

**Pabellones con líneas de varios deportes:** haz clic en *Elegir el color de las líneas* y luego en una línea de tu deporte (antes haz zoom): solo cuentan las líneas de ese color, oscuras o claras. Con *Excluir líneas*, un clic en una línea magenta quita ese trozo y arrastrar borra bajo el pincel: quita todo lo que no pertenece a tu campo (otros deportes, jugadores, paredes) y luego *Buscar el campo automáticamente*.

**Corregir a mano:** los puntos colocados se pueden agarrar y mover con el ratón. Los rombos azules en el borde de la imagen muestran dónde una línea del campo sale de la imagen: arrastra uno a la línea real y ese lugar cuenta como punto adicional (útil cuando las esquinas quedan fuera). **⌘Z** deshace, **⇧⌘Z** rehace (Windows: Ctrl+Z, Ctrl+Y): para puntos, el resultado automático, las líneas excluidas, el color de línea y el objetivo.

### 3b · Medir el tamaño de los jugadores

Haz clic en *Medir*. El programa mira una docena de imágenes y aprende qué tamaño tiene un jugador en cada fila de la imagen. Después, cada franja se analiza con el tamaño de tesela adecuado (`--tile auto`): la detección mejora y es aproximadamente el doble de rápida. Necesita la calibración de 3a. Una vez por posición de cámara.

### 3c · Colores de camiseta

1. Haz clic en *Detectar colores*. El programa recoge los colores de camiseta de los jugadores en el campo y los reparte en dos equipos. En el registro ves los grupos de color encontrados.
2. Ajusta los colores:
   * **Local / Visitante (detección)** – los colores tal como los ve la cámara. Se rellenan solos; con *Intercambiar* cambias local y visitante si están al revés. Si falla («equipos indistinguibles»), elige los dos colores a mano.
   * **Camisetas de portero** (fútbol, futsal, balonmano, hockey, lacrosse) – si los porteros llevan otro color que su equipo, marca *Camisetas de portero*. *Detectar colores* propone los colores de los porteros a partir de las áreas; si no está seguro de qué portero es de qué equipo, lo dice: entonces usa *Intercambiar colores de porteros*. Sin esto, un portero con otra camiseta se confunde con un árbitro o no se detecta. Baloncesto y los deportes sin camiseta de portero no muestran la opción. En el minimapa los porteros se dibujan a rayas.
   * **Local / Visitante (visualización)** – los colores con los que se dibujan los puntos. Elige lo que quede bien, p. ej. blanco y un azul claro. Un color muy oscuro se ve mal en el minimapa oscuro.
   * **Color de los árbitros** – el color de la camiseta de los árbitros (normalmente negro o amarillo). Así el programa encuentra a los árbitros aunque el modelo no los reconozca.
3. **Figuras y camisetas** (cámbialo solo si hace falta):
   * **Zona de la camiseta, arriba / abajo** – qué parte del recuadro del jugador muestra la camiseta, como proporción de la altura desde arriba. El valor por defecto, de 0,18 a 0,5, va bien para personas. Ajústalo para figuras con otras proporciones (mascotas, animaciones) y vuelve a ejecutar *Detectar colores*.
   * **Ajustar la muestra a los colores de camiseta** – ayuda con colores vivos y claramente distintos (rojo contra azul) y cuando hay zonas del campo pintadas en un color de equipo. Déjalo desactivado para claro contra oscuro: ahí asigna más jugadores al equipo equivocado.
   * **Partido sin árbitros** – así nadie se toma por árbitro por llevar un color de camiseta inusual.

![Colores de camiseta y figuras](img/es/step3-colours.webp)
*Colores de camiseta y figuras: para los personajes animados del vídeo de prueba la franja de la camiseta está más abajo (0,3 a 0,65) y la muestra de color se apoya en el rojo y el azul.*

### 3d · Dirección de juego

En deportes con porterías o canastas (baloncesto, fútbol, fútbol sala, balonmano, hockey, lacrosse): **El local ataca al principio hacia** *izquierda* o *derecha* (como en el minimapa) y, si hace falta, **Cambio de campo en** como tiempo del vídeo, p. ej. `20:00`. Tiros, tiros libres, córneres, penaltis y lanzamientos de 7 m cuentan entonces para el equipo que ataca esa portería, aunque el color de la camiseta del tirador se haya reconocido mal. Con *Estimar automáticamente*, las estadísticas deducen la dirección de los intentos y solo la aplican si es clara (al menos 6 intentos, encaja el 70 %). El paso 7 muestra bajo el mapa de tiros qué dirección se aplica y cuántos intentos se reasignaron.

### 3e · Marcador (baloncesto, opcional)

Si el marcador del pabellón se ve en el panorama, el resultado puede leerse de él. **Calibrar el marcador** abre una página con una imagen en el tiempo elegido: haz clic en las cuatro esquinas del marcador, deja que proponga los campos de dígitos (puntos a la izquierda y a la derecha, reloj, periodo; todos se pueden ajustar), elige si los puntos del local están a la izquierda o a la derecha y guarda. Los campos quedan en `scoreboard.json` en el proyecto; al procesar se lee el marcador a la vez (opción *Leer el marcador*).

## Paso 4 · Procesar

1. **Segmentos.** Cada fila es un proceso: *Nombre*, *Inicio* y *Fin* como `min:s` (o `h:min:s`, o segundos). Un fin vacío significa hasta el final del vídeo; así puedes analizar solo una parte de una grabación larga. Dividir un partido en cuartos es más seguro – una interrupción cuesta un cuarto, no el partido entero. *Añadir segmento* añade una fila.
2. **Salidas** (marca las casillas):
   * *Vídeo del minimapa* – el minimapa sobre fondo oscuro.
   * *Superposición con transparencia (.mov)* – el minimapa con fondo transparente, para superponerlo en un editor o en OBS. *Fondo oscuro de la superposición* (0–1) añade una superficie oscura semitransparente para que se lea sobre una imagen clara; 0,6 es un buen comienzo.
   * *Panorama con recuadros y minimapa (para comprobar)* – tu panorama con los recuadros de detección y el minimapa en una esquina. Úsalo para **comprobar la calidad** en el primer segmento.
   * *Datos (.jsonl)* – una entrada por imagen con todas las posiciones.
   * *Datos de detección para reevaluar (.dets.jsonl)* – guarda detecciones y lecturas de dorsales; `reco-minimap replay` reevalúa el partido en segundos con otros colores, umbrales o plantillas, sin modelo. También escribe un informe de tiempos (`.metrics.json`).
   * *Identificar a los jugadores en todo el partido (tras el análisis, tarda más)* – Combina tres cosas: quién está en la pista según la alineación, el dorsal y el aspecto (pelo, mangas, zapatillas; aprendido solo de este partido, sin reconocimiento facial) y adónde puede haber llegado alguien entre dos imágenes. Necesita la lectura de dorsales, ambas plantillas y el archivo de resultado; mejor con el marcador. Se comprueba a sí mismo y no cambia nada si es demasiado inseguro.
3. **Detectar cada N fotogramas.** 5 es un buen comienzo: la detección se ejecuta en uno de cada 5, el vídeo del minimapa se interpola a la cadencia completa y sigue viéndose fluido. Más alto es más rápido; más bajo, más preciso.
   **Más rápido o más preciso:** *Teselas adaptativas* busca solo alrededor de los jugadores del fotograma anterior y hace un barrido completo cada segundo – más rápido cuando los jugadores ocupan pocas teselas. *Más preciso para jugadores lejanos* usa teselas más pequeñas: el modelo ve más grandes a los jugadores lejanos; el análisis tarda más. Por defecto, las teselas se ajustan al tamaño de entrada del modelo.
4. **Opacidad de jugadores no detectados.** 1 deja a un jugador oculto totalmente visible en su posición estimada; valores menores lo atenúan.
5. **Cálculo.** *automático* elige CoreML en un Mac. Deja *CoreML* en `all`.
6. Haz clic en **Iniciar**. Una ventana muestra el progreso (con varios tramos, también cuál está en curso) y, al final, los archivos escritos. *Cancelar* pregunta si quieres conservar o borrar lo procesado hasta ahora.

**¿Dónde están mis archivos?** En `<carpeta del proyecto>/out/`, con el nombre del segmento (`segmento1.mp4`, `segmento1.mov`, `segmento1_pip.mp4`, `segmento1.jsonl`). La lista bajo los ajustes muestra los archivos más recientes con *Mostrar en la carpeta*.

**Haz primero una prueba corta.** Toma un segmento de 20–60 segundos con la casilla *Panorama con recuadros y minimapa* marcada. Abre `…_pip.mp4` y comprueba:

* ¿Están los puntos sobre las personas correctas y en los lugares correctos del campo? Si no, la calibración necesita más puntos o mejor repartidos (paso 3a).
* ¿Hay puntos fantasma o que saltan? Algunos saltos son normales; muchos indican una mala calibración o colores demasiado parecidos.
* ¿Están marcados los árbitros? Si no, revisa el color de los árbitros (paso 3c).

Después procesa el partido entero.

![Paso 4](img/es/step4.webp)
*Paso 4: un segmento (0:00 a 0:08), las cuatro salidas marcadas. El registro de abajo muestra el resumen del proceso.*

![Los archivos terminados bajo el botón Iniciar](img/es/step4-results.webp)
*Los archivos terminados bajo el botón Iniciar: el nombre abre el archivo, *Mostrar en la carpeta* lo selecciona en el Finder, la ruta abre la carpeta de resultados.*

### Dorsales (opcional)

En el paso 4 está la sección *Leer y mostrar los dorsales*.

1. Haz clic una vez en *Descargar modelo* (unos 11 MB). El estado cambia a «Modelo de dorsales instalado».
2. En **2 · Vídeo › Equipos**, introduce los nombres de equipo y los **dorsales de las plantillas** de ambos equipos, separados por comas (`4,7,10,12,23`). La lectura elige entonces solo entre esos números – mucho más fiable. En fútbol, balonmano, hockey, etc., marca a los porteros con `g` tras el número (`1g,4,7,12g`): con el color de la camiseta de portero definido (paso 3c), el dorsal de un portero se busca solo entre los porteros y el de los demás solo entre los jugadores de campo.
3. Marca *Leer y mostrar los dorsales* y ejecuta un segmento.
4. **El tamaño decide.** Un dorsal se lee a partir de unos 10 px de altura de cifra, es decir, jugadores de unos **80 px de alto**. Al final del proceso, el registro indica qué tamaño tienen los jugadores en tu vídeo y si basta. Si no, exporta con Reco una versión mayor del mismo panorama (misma línea de tiempo, misma cadencia) e indícala en *Panorama de mayor resolución para los dorsales*. La detección sigue en el vídeo pequeño.
5. Los dorsales aparecen sobre los puntos cuando están confirmados. Los jugadores cuya espalda nunca se ve se quedan sin número.
6. **Leído o deducido.** Como una persona, el programa también deduce: si solo se ve un «4» y la plantilla tiene un 34 pero ningún 4, es el 34; un dorsal pertenece a un solo jugador a la vez – si un compañero es claramente el 4, el leído a medias recibe el siguiente dorsal más probable; y si se conocen cuatro de los cinco jugadores en pista y la alineación, el quinto es el dorsal restante. Tras el análisis, los dorsales se completan a lo largo de cada pista seguida sin interrupción, también antes de la primera lectura. Los dorsales deducidos aparecen como *deducido* en los datos (`"status": "inferred"`), en la revisión y en la estadística de tiempo de juego.

**Los cambios** aparecen en el registro (`CAMBIO local en 12:34: #7 -> #12` para un cambio confirmado, «posible cambio» cuando alguien salió del campo por una línea de banda y alguien entró, sin conocerse los dorsales), en `events` del archivo de datos y en el paso 6.

### Situaciones de juego (opcional)

Marca *Detectar situaciones de juego* (en el paso 4, también en el paso 5). El programa reconoce entonces las **formaciones en las interrupciones** y, en baloncesto, los **intentos de tiro**:

* Baloncesto: salto inicial, tiro libre, saque de banda, tiro de 2 y de 3 puntos, cambio.
* Fútbol: saque inicial, penalti, córner, saque de banda, cambio.
* Balonmano: saque de centro, lanzamiento de 7 m, saque de banda, cambio.
* Fútbol sala, hockey, rugby, lacrosse: ver el [catálogo por deporte](SCENARIOS.es.md).

Qué puedes esperar:

* Una situación se anuncia cuando la formación se ha mantenido un momento – p. ej. un jugador en la línea de tiros libres, tres en la zona, todos los demás parados. En el registro aparece entonces p. ej. `SITUACIÓN tiro libre izquierda (local) en 12:34 (confianza 0.85)`.
* **Compruébalo primero con un segmento corto** y compara con el vídeo. Los umbrales son primeras estimaciones; puede anunciarse un saque de banda cuando un jugador simplemente está en la línea, y una situación se pierde si muchos jugadores no se detectan.
* **Los tiros de 2 y 3 puntos** necesitan que el balón se encuentre al soltarlo. Indican el tipo de intento, no si entró. La indicación «cerca de la línea» significa que el error de posición es tan grande como la distancia a la línea de 3 puntos.
* Las escenas figuran en el archivo de datos como eventos con `"type": "scene"` y en el paso 6.

## Paso 5 · En vivo (opcional)

El modo en vivo ofrece una página de superposición transparente para OBS mientras corre el vídeo. Está pensado para retransmisiones; para la edición posterior usa la superposición `.mov` del paso 4.

1. *Fuente*: un archivo o una dirección de flujo (`srt://…`, `rtmp://…`, `udp://…`). Para una primera prueba, elige un archivo de vídeo y marca *Reproducir el archivo en tiempo real*.
2. Introduce *Tamaño* (p. ej. `1920x1080`) y *Fotogramas/s*. Deja el puerto (8765) salvo que esté ocupado.
3. Haz clic en *Iniciar en vivo*. La página muestra la dirección de la superposición, p. ej. `http://127.0.0.1:8765/`.
4. **En OBS:** añade una fuente *Navegador*, pega la dirección, ancho 1400 y alto 800. El fondo queda transparente.
5. Abre la dirección con `?floor=1&debug=1` en un navegador normal para probar sin OBS (suelo oscuro, línea de estado).
6. *Detener* lo termina.

El modo en vivo necesita el mismo panorama completo con el que calibraste, no el encuadre dirigido por IA.

![Paso 5 durante una sesión en directo](img/es/step5.webp)
*Paso 5 durante una sesión en directo: *Dirección del overlay* muestra la dirección para OBS y un enlace de prueba.*

![Overlay en directo](img/overlay.webp)
*El overlay en directo con `?floor=1` (fondo oscuro para probar); en OBS el fondo es transparente. El anillo naranja marca quién tiene el balón.*

### Elegir tiradores en el móvil (baloncesto)

En baloncesto con el marcador calibrado (paso 3), una persona junto a la pista puede nombrar al tirador tras cada canasta con un toque, mucho más fiable que la asignación automática en la canasta lejana.

1. Marca *Elegir tiradores en el móvil* y *Accesible desde otros dispositivos de la red* e inicia el directo.
2. En *Enlace para el móvil* aparece una dirección con una clave secreta. Envíala solo a quien elige los tiradores (por ejemplo por AirDrop o mensaje); el móvil debe estar en la misma Wi-Fi.
3. Cuando el marcador indica puntos, aparece una tarjeta en el móvil: equipo, doble/triple/tiro libre, marcador y reloj. Arriba las propuestas del programa, debajo toda la plantilla y *desconocido*. Basta un toque.
4. El resumen anuncia la canasta al instante y añade el tirador en cuanto se elige («2 puntos de #8»). En el segundo tiro libre aparece primero el tirador del primero. *cambiar* corrige una elección.

La elección también se guarda en el archivo de resultados y cuenta en las estadísticas como una revisión en la pestaña *Canastas*. *Crear un enlace nuevo* invalida el enlace antiguo desde el próximo inicio.

## Paso 6 · Evaluación

Los pasos 6 y 7 trabajan con los archivos de datos (`.jsonl`) de `out/`, pero miran cosas distintas: **el paso 6 comprueba la detección**, es decir, con qué fiabilidad se siguió a jugadores, árbitros y balón. **El paso 7 muestra el partido**: intentos, posesión y dónde estuvieron los equipos. Mira primero el paso 6: si sus valores son malos, las cifras del paso 7 también son inseguras.

### Informe de detección

En *Evaluación* elige un archivo `.jsonl` y haz clic en *Evaluar*. El informe aparece en la ventana de progreso y en el registro y responde a esto:

| Línea | Qué es buena señal |
|---|---|
| `exactamente 5+5 en el …% de las imágenes` (baloncesto) | más del 70 % |
| `IDs de jugador distintos: local …, visitante …` | como mucho unos 8 por equipo (más significa que los puestos se reasignan a menudo) |
| `Visibles …%` | más del 85 % |
| `pasos en el límite de velocidad` | menos del 3 % |
| `2 árbitros en el …%` | alto si hay árbitros en el campo |
| `Balón: retenido / en vuelo / suelto / desconocido` | la parte «desconocido» muestra cuántas veces no se encontró el balón; con un modelo de balón débil puede ser alta |
| `Cambios: …` | la lista de cambios con hora y dorsales |
| `Situaciones: …` | cada situación reconocida con hora, equipo y confianza – compara algunas con el vídeo |

![Paso 6](img/es/step6.webp)
*Paso 6: el informe del archivo de datos en el registro.*

### Pizarra táctica

En *Pizarra táctica* detienes un resultado en un *Momento* (p. ej. `12:30`) y abres ese momento como pizarra táctica: todos los jugadores y el balón están donde estaban en ese instante, *Recorrido (s)* dibuja los últimos segundos de sus trayectorias. En la pizarra puedes mover jugadores, dibujar y guardar; una pizarra guardada para el mismo momento se vuelve a abrir como la dejaste. Más en [Tactics board scenes](../README.md#tactics-board-scenes) (en inglés).


### Visor 3D (alfa)

*Abrir el visor 3D* muestra el resultado elegido como escena 3D, si quieres desde el momento fijado para la pizarra táctica. Por ahora solo está disponible para baloncesto, futsal y fútbol. Gira la vista con el ratón o el dedo; un clic en un evento salta a dos segundos antes.

El **vídeo del partido** puede avanzar sincronizado: *Vídeo pequeño* (se puede mover y cambiar de tamaño), *Lado a lado* o *Uno sobre otro*. Si no es el correcto, elige otro con *Elegir vídeo …*. El navegador debe poder reproducir el formato; lo más seguro es H.264 en MP4.

Las posiciones vienen del resultado, **los movimientos de piernas y brazos son solo ilustrativos**. En baloncesto la altura del balón es una estimación y cada tiro detectado va al aro, también el fallado. En futsal y fútbol el balón está siempre en el suelo; su posición se desvía en los balones altos.

## Paso 7 · Estadísticas

Elige arriba un archivo `.jsonl` de `out/`. Las estadísticas siguen el deporte de la calibración (`court.json`) y necesitan esa calibración. Se cuentan **intentos**: la detección no ve si un tiro entra. Cada punto, celda y barra muestra sus valores exactos cuando el ratón se detiene encima.

### Cifras clave

Las tarjetas de arriba muestran los intentos por equipo, la **posesión** (proporción del tiempo en que un jugador del equipo tiene el balón), *Balón visto* (en qué porcentaje de los fotogramas se encontró el balón) y la duración con la hora de inicio y fin en el vídeo. Si *Balón visto* es bajo, la posesión y los intentos tienen huecos.

### Mapa de tiros

Cada intento aparece en su lugar del campo, con el color del equipo; la forma indica el tipo (círculo 2 puntos o tiro, rombo 3 puntos, triángulo tiro libre o 7 m). *Ambos / Local / Visitante* filtra, *Tabla* muestra los mismos intentos como lista con hora, equipo, tipo, zona y distancia.

* **Baloncesto:** los tiros vienen de la detección de situaciones de juego; tiene que haber estado activa al procesar (paso 4).
* **Deportes de portería:** un intento es un vuelo rápido del balón que empieza a distancia de tiro y apunta a una portería.

### Intentos por zona

A la izquierda, un mapa de calor de los intentos: el campo se divide en celdas de unos 2 × 2 m; cuanto más oscura una celda, más intentos salieron de allí. A la derecha, la proporción de cada zona como barra con su número (baloncesto: zona restringida, pintura, media distancia, triple de esquina, triple frontal, tiro libre; fútbol: área chica, área grande, fuera del área; balonmano: 6 m, extremo, primera línea, 7 m; fútbol sala, hockey y lacrosse según la distancia). El filtro *Ambos / Local / Visitante* también se aplica aquí.

### Intentos por tramo

El vídeo se divide en tramos de igual duración (cuatro en baloncesto, hockey, lacrosse y fútbol americano, cinco en voleibol, si no dos); barras por equipo y debajo la diferencia local – visitante por tramo. El programa no conoce el reloj del partido: las interrupciones cuentan, y un tramo no es lo mismo que un cuarto o una parte salvo que el vídeo sea exactamente un periodo.

### Posesión y balón en el campo

Una barra reparte el tiempo de posesión entre local y visitante. En los deportes de campo, *Balón en el campo* muestra cuánto tiempo estuvo el balón en el tercio izquierdo, en el centro y en el tercio derecho («izquierda» y «derecha» como en la imagen de la cámara).

### Mapa de calor de posiciones

La tarjeta *Posiciones* es un mapa de calor: muestra dónde estuvo un equipo o el balón durante el vídeo.

![Paso 7 – mapa de calor](img/es/step7-heat.webp)
*Paso 7: mapa de calor de posiciones, arriba la elección Local / Visitante / Balón.*

* **Cambiar:** *Local*, *Visitante* o *Balón* elige de quién se muestran las posiciones. Los equipos aparecen en el color de acento, el balón en naranja.
* **Cómo se hace:** el campo se divide en 24 celdas a lo largo y en un número proporcional a lo ancho. En cada fotograma, cada celda cuenta cuántos jugadores del equipo estaban en ella (o si el balón estaba allí). Solo cuentan los jugadores **visibles** con equipo: las posiciones estimadas de jugadores ocultos, los árbitros y los jugadores sin color de equipo no cuentan. El balón solo cuenta en los fotogramas en que se encontró.
* **Cómo leerlo:** cuanto más intensa una celda, más tiempo; la celda más intensa es la más visitada y las demás se miden respecto a ella. Las celdas vacías quedan en blanco. Deja el ratón sobre una celda para ver su proporción de todas las posiciones contadas, en porcentaje.
* **Para qué:** ¿dónde defiende un equipo, a qué altura se coloca, por qué lado ataca, dónde pasa más tiempo el balón? Compara *Local* y *Visitante* en el mismo tramo, o dos tramos del mismo equipo (p. ej. primera y segunda parte como archivos separados).
* **Límites:** los jugadores lejos de la cámara se detectan con menos frecuencia, así que el lado lejano suele verse más pálido. Los cambios de campo en el descanso se mezclan si ambas partes están en un solo archivo. Las posiciones fuera del campo no cuentan.

### Forma del equipo

La tarjeta *Forma del equipo* muestra qué tan ancho y profundo se coloca cada equipo. Solo usa las posiciones de los jugadores, así que no necesita detectar goles ni tiros.

![Paso 7 – forma del equipo](img/es/step7-shape.webp)
*Paso 7: forma del equipo, arriba la evolución de la anchura, abajo la colocación media con balón en la sección 1.*

* **Anchura y profundidad:** la *anchura* se mide a lo ancho del campo, del jugador más abierto de un lado al del otro; la *profundidad*, a lo largo. Si hay 7 o más jugadores visibles de un equipo, el más alejado del equipo (normalmente el portero) no cuenta para la profundidad. Una imagen solo cuenta si se ven al menos 3 jugadores del equipo.
* **Con / sin balón:** arriba están las medias de cada equipo, separadas según la posesión. Posesión significa: el equipo del último jugador que tuvo el balón. Sin detección de posesión (por ejemplo en deportes en los que el programa no determina quién lleva el balón) solo hay *Todo*.
* **Evolución:** anchura o profundidad a lo largo del tiempo, como media móvil, para que se vea la tendencia. Deja el ratón sobre el gráfico para ver los valores de ambos equipos en ese momento.
* **Colocación media:** para cada sección de tiempo, y para *Con balón*, *Sin balón* o *Todo*, el campo muestra la posición media de cada puesto, el centro del equipo (+) y un rectángulo con la anchura y profundidad medias. Los puestos visibles en menos de una quinta parte de la sección no aparecen.
* **Para qué:** ¿Está un equipo más junto en la sección 3 que al principio? ¿Cuánto se cierra sin balón y cuánto abre el campo con balón?
* **Límites:** los valores describen al equipo, no a jugadores concretos: sin dorsales, dos puestos pueden intercambiar persona y la colocación media se difumina. Los jugadores lejos de la cámara se detectan menos, lo que puede subestimar la anchura.

### Marcador (estimado)

La detección no ve directamente si un tiro entra. Sí ve cómo se reanuda el juego: en **baloncesto**, tras una canasta el otro equipo saca desde la línea de fondo bajo esa canasta en pocos segundos; en **fútbol, fútbol sala, balonmano, hockey y lacrosse**, el otro equipo hace el saque de centro tras un gol. Con ello la tarjeta estima el marcador y lista cada tanto con tiempo, equipo, puntos y *probable* o *posible*. Los tiros libres no se cuentan; en voleibol, rugby y fútbol americano no se puede estimar. Compruébalo con los clips y ajusta la dirección de juego en el paso 3 para que los equipos sean más fiables.

### Marcador leído (baloncesto)

Con el marcador calibrado, el resultado se lee en lugar de estimarse: la tarjeta muestra el resultado, el periodo y cada cambio con tiempo, equipo y puntos. Cada +1/+2/+3 se asigna al intento correspondiente justo antes (tiro libre para +1, tiro de 2 para +2, tiro de 3 para +3, mismo equipo, hasta 20 s antes). El lanzador recibe los puntos, con una probabilidad y si su dorsal se **leyó** en él o se **dedujo** a lo largo de la trayectoria. Sin un intento que encaje, los puntos van solo al equipo. *Puntos por jugador* los suma. El marcador muestra los cambios uno o dos segundos tarde; se tiene en cuenta. Una corrección en el marcador (el resultado baja) anula la última asignación.

### Estadísticas de jugadores (baloncesto con marcador)

Una tabla por equipo, una fila por dorsal: **minutos** en el campo, **puntos** con **triples, tiros de 2 y tiros libres** anotados, **fallos** (3/2/TL) y **+/−**: los puntos del equipo menos los del rival mientras el jugador estaba en el campo. Los puntos vienen del marcador; el tirador se determina como en directo (+1: el jugador solo en la línea de tiros libres; +2/+3: el intento detectado o, si no, el jugador del equipo más cercano al aro). Los fallos solo cuentan los intentos vistos sin puntos después.

**Todo se determina electrónicamente y puede contener errores.** No sustituye un acta oficial.

### Tiempo de juego por jugador

Tiempo en el campo por dorsal, para local y visitante, con la parte de la duración del vídeo. Cada rastro seguido sin interrupción cuenta para el dorsal que más se leyó en él; los rastros sin dorsal aparecen como *sin dorsal leído*. Hace falta activar *Leer y mostrar los dorsales* al procesar. Los nombres salen de la plantilla del paso 4 (`7:Anna`).

### Pestañas y vídeos

Las estadísticas se dividen en pestañas: **Resumen** (cifras clave, marcador, periodos), **Jugadores** (estadísticas por jugador), **Canastas** (revisar los tiradores, solo baloncesto con marcador), **Tiros** (mapa de tiros, zonas), **Equipo** (posesión, mapa de calor, forma) y **Vídeos**. Se recuerda la última pestaña elegida.

En **Vídeos** varios momentos se unen automáticamente en un vídeo; los que se solapan se fusionan. Elige *Mejores jugadas (todas las canastas)*, *Todo de local* / *visitante* o *Por jugador local* / *visitante (separado)*: esto último crea un vídeo por dorsal a partir de las canastas asignadas por el marcador y la lectura de dorsales (determinado electrónicamente, puede contener errores). Los archivos van a `out/videos/` con el nombre `Año.Mes.Día_Nombre.mp4`, p. ej. `2026.11.15_Jugador13.mp4`; con un segundo partido el mismo día se añade `_2`. La fecha sale de la hora de grabación del vídeo, si no de la fecha del archivo.

### Revisar canastas

Quién anotó una canasta se determina electrónicamente; en la canasta lejana suele ser incierto. En la pestaña **Canastas** revisas cada canasta en pocos segundos: a la izquierda todas las canastas con tiempo, equipo, puntos, marcador y el tirador asignado (✓ = revisada). A la derecha se repiten los últimos 6,5 segundos antes de la canasta, ampliados alrededor de la canasta (pausa y deslizador para detener). Debajo están las **propuestas** del programa y toda la **plantilla** del equipo como botones; un clic elige el tirador y pasa a la siguiente canasta sin revisar. *Tomar la propuesta* confirma la elección del programa, *desconocido* deja la canasta sin tirador, *Deshacer la revisión* restaura la asignación electrónica.

Tu elección se guarda en el proyecto (equipo y marcador tras la canasta) y cuenta de inmediato para los puntos por jugador, el box score y los vídeos de jugadores, también tras analizar de nuevo el mismo partido. El vídeo del paso 2 debe seguir en el mismo lugar.

### Momentos clave y clips

La lista muestra intentos, situaciones de juego y cambios confirmados con hora, equipo y zona. Marca momentos (*Todos* los marca todos) y haz clic en *Cortar clips*: cada uno da un clip breve del vídeo en `out/clips/`, de 6 s antes a 4 s después del momento. *Mostrar clips* abre la carpeta. El vídeo del paso 2 tiene que seguir en el mismo sitio.

### Simulación del resumen en directo

¿Qué habría publicado el resumen en directo con este vídeo? La tarjeta muestra las entradas, las entradas cada 10 minutos, los cambios confirmados y posibles, las situaciones de juego y el mayor silencio. *Simular resumen en directo* crea `liveticker.json` (o marca la salida *Archivo del resumen* en el paso 4), *Ver resumen* muestra la página como la habrían visto los espectadores. Así sabes antes de un partido si merece la pena. Los nombres de equipo y la visualización (números/nombres) vienen del paso 5.

---

## Actualizar

**Novedades:** tras una actualización, la interfaz muestra una vez qué ha cambiado; después, un clic en el número de versión junto al nombre lo vuelve a mostrar. En la app de Mac, *Reco Minimap → Acerca de Reco Minimap* muestra las novedades de la versión instalada.

**App de Mac:** cuando sale una versión nueva, la app pregunta al arrancar: *La versión … está disponible. ¿Instalarla ahora?* Descarga la actualización, comprueba su firma, cambia a ella y se reinicia; tus proyectos quedan como están. Si hay una tarea en curso, la actualización espera. A mano: menú *Reco Minimap → Check for Updates…*.

**Zip de Windows y Linux:** descarga el zip nuevo de la página de versiones y descomprímelo.

**Compilado por ti (cargo):** como se describe abajo.

Al arrancar, la interfaz pregunta una vez a GitHub si hay una versión más reciente. Solo se envía la consulta: ningún vídeo, imagen ni dato del proyecto.

* Si la hay, aparece arriba un **aviso azul** con el número de versión, un enlace *¿Qué hay de nuevo?* y el botón *Instalar ahora*.
* *Instalar ahora* descarga el código fuente de esa versión y vuelve a compilar el programa. Tarda unos minutos y necesita la misma instalación de Rust con la que instalaste el programa. El registro muestra el progreso.
* Después detén el programa en el terminal con **Ctrl+C** y vuelve a iniciarlo.

En la línea de comandos: `reco-minimap update` indica si hay algo nuevo; `reco-minimap update --yes` lo instala. La comprobación al arrancar se desactiva con `reco-minimap ui --no-update-check`.

## Usar los resultados

**Superponer el minimapa en un vídeo del partido con ffmpeg** (`segmento1.mov` sobre `partido.mp4`, abajo a la derecha, 480 px de ancho):

```bash
ffmpeg -i partido.mp4 -i out/segmento1.mov \
  -filter_complex "[1:v]scale=480:-1[m];[0:v][m]overlay=W-w-30:H-h-30:format=auto" \
  -c:v libx264 -crf 18 -pix_fmt yuv420p -c:a copy partido_con_minimapa.mp4
```

La superposición empieza en el instante de inicio del segmento; usa `-ss` en el vídeo del partido si tu segmento no empezaba en cero. Para partidos enteros en varios segmentos, `scripts/run_game.sh` se encarga del proceso y de la superposición.

**Los datos** (`.jsonl`) sirven para tus propios análisis: un objeto JSON por imagen procesada, con las posiciones en metros en el sistema del campo (`x` a lo largo desde la izquierda, `y` a lo ancho desde la línea de banda del fondo), el estado de cada jugador (`visible`, `occluded`, `lost`), el estado del balón (`held`, `flight`, `loose`, `unknown`) y los eventos.

---

## Si algo no funciona

| Mensaje o síntoma | Qué hacer |
|---|---|
| No se encuentra la biblioteca ONNX Runtime / barra roja arriba | Apunta `ORT_DYLIB_PATH` a `libonnxruntime…dylib` (versión 1.24 o posterior) e inicia `reco-minimap ui` desde el mismo terminal. Ver [Instalación](#instalación). |
| El proveedor CoreML no está incluido | Usa la biblioteca del paquete de Python (`pip install onnxruntime`), no la de Homebrew – o pon *Cálculo* en `CPU`. |
| No se encuentra ffmpeg | `brew install ffmpeg` |
| *Examinar …* no hace nada | Los diálogos de archivo necesitan macOS (o `zenity` en Linux). Pega la ruta en su lugar. |
| `zsh: command not found: #…` | No pegues en el terminal líneas que empiecen por `#` – zsh no las trata como comentarios. |
| *Detectar colores* falla | Revisa la calibración (solo cuentan los jugadores dentro del campo calibrado) y pon los colores a mano. |
| Pocos jugadores detectados | Ejecuta *Medir* (3b). El programa ya sigue a un jugador con detecciones inseguras (desde 0,30) pero solo crea un punto con una segura (desde 0,60); si el modelo es inseguro en todo tu material, baja `--thr-player` en la línea de comandos (p. ej. 0,5). Una imagen pequeña o borrosa limita al modelo. |
| El balón se encuentra poco (modelo predeterminado) | El modelo general de Reco camera es menos seguro con el balón. Importa un modelo entrenado en Reco Trainer para el deporte y elígelo en el paso 1. Con el modelo predeterminado rigen umbrales más bajos (jugadores desde 0,35, balón desde 0,20). |
| *Descargar modelo* falla | Necesita una vez conexión con GitHub. Si ya tienes `yolo26n.onnx` (p. ej. de Reco camera): `reco-minimap fetch-model --from /ruta/a/yolo26n.onnx`. |
| Colores de equipo erróneos, o puntos del color equivocado | Pon los colores a mano en 3c. Con colores vivos o zonas de campo coloreadas, activa *Ajustar la muestra a los colores de camiseta*. |
| Dos «árbitros» aunque no hay ninguno | Activa *Partido sin árbitros* en 3c. |
| Puntos en el lugar equivocado | Vuelve a calibrar con más puntos por todo el campo; el campo verde debe coincidir con las líneas reales. |
| Faltan los árbitros | Ajusta el color de la camiseta de los árbitros (3c). |
| Muy lento | *Detectar cada N fotogramas* con un N mayor; *Cálculo* en CoreML; ejecuta *Medir* para necesitar menos teselas. |
| Los dorsales se quedan vacíos | ¿Está instalado el modelo de dorsales? ¿Son los jugadores lo bastante grandes (resumen al final del proceso)? ¿Has introducido las plantillas? |
| Puerto ocupado | Inicia con `reco-minimap ui --port 8800`. |

¿Atascado? Mira el registro (al pie de la página): muestra el comando exacto (`$ reco-minimap …`). Puedes copiarlo en un terminal y obtener la misma salida con más detalle.
