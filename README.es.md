<div align="center">

<img src="assets/voltray.svg" width="96" alt="">

# Voltray

**La batería de todos tus dispositivos inalámbricos y el estado de tu PC, a un clic en la bandeja de Windows.**

[**Descargar para Windows**](../../releases/latest/download/VoltraySetup.exe) · [Todas las versiones](../../releases) · [English](README.md)

</div>

![Voltray: pestañas Resumen, Dispositivos, Sistema y Audio](docs/images/panel-es.png)

## Instalar

1. Descarga [`VoltraySetup.exe`](../../releases/latest/download/VoltraySetup.exe).
2. Ábrelo y sigue los pasos. No pide permisos de administrador.
3. Haz clic en el ícono de Voltray, junto al reloj. Si no lo ves, búscalo en la flecha **^** y arrástralo a la barra de tareas.

> [!NOTE]
> El instalador todavía no está firmado, así que Windows puede mostrar **"Windows protegió su PC"**. Elige **Más información → Ejecutar de todas formas**.

**Requiere** Windows 11 de 64 bits, o Windows 10 versión 1809 o posterior. Windows 10 todavía no está probado.

## Actualizar

Descarga la [última versión](../../releases/latest) y ábrela. Reemplaza a la anterior y conserva tus ajustes.

Voltray te avisa cuando hay una versión nueva: aparece un aviso en la pestaña **Resumen**, con un botón que abre la página de descarga. Nunca descarga ni instala nada por su cuenta. Para desactivarlo, ve a **Ajustes → Buscar actualizaciones**.

La versión 0.3.1 no tiene este aviso, así que actualízala a mano una vez.

## Qué hace

| Pestaña | Qué muestra |
| --- | --- |
| **Resumen** | Baterías, procesador, gráfica, memoria, red, volumen, brillo del monitor y tus accesos. Tú eliges las secciones. |
| **Dispositivos** | Nivel, conexión y tiempo restante estimado de cada dispositivo. |
| **Sistema** | La actividad del último minuto, los programas que más consumen y el espacio libre en los discos. |
| **Audio** | Dispositivo de salida, volumen de cada app y silencio del micrófono para todo el sistema. |

- **Ícono útil.** La V se llena según tu batería más baja, y se pone verde cuando todo está cargando. Si queda poca batería o el PC está caliente, muestra el número. También puedes elegir anillo, batería o número.
- **Accesos.** Hasta 11 programas, archivos o carpetas, a un clic. Agrégalos con **+**; con clic derecho puedes moverlos o quitarlos.
- **Brillo.** Un control por cada monitor externo que lo permita, sin buscar sus botones.
- **Avisos que esperan.** Los de batería baja y temperatura alta no tapan los juegos en pantalla completa. Puedes posponerlos o silenciarlos por el día.
- **A tu gusto.** Tema claro y oscuro, seis colores, dos vistas, y tus propios nombres, íconos y orden para los dispositivos.
- **Liviano.** Unos 3 MB de memoria al iniciar, 15 MB con el panel abierto y 7 MB después de cerrarlo.

<img src="docs/images/alerts-es.png" width="460" alt="Avisos de batería baja y temperatura alta">

## Dispositivos compatibles

| Dispositivos | Conexión | Probado con |
| --- | --- | --- |
| Mouse, teclados y auriculares Logitech (HID++ 2.0) | Receptor, cable o Bluetooth | PRO X Wireless |
| HyperX Cloud Flight S | Receptor USB | Cloud Flight S |
| PlayStation DualSense y DualSense Edge | Cable o Bluetooth | DualSense, por cable |
| Teléfonos, auriculares y otros cuya batería muestra Windows | Bluetooth | iPhone |
| AirPods y Beats, con cada auricular y el estuche | Bluetooth | Todavía sin probar |

¿Falta el tuyo o marca mal? [Abre un issue](../../issues) con el modelo exacto y cómo lo conectas.

## Temperatura del CPU (opcional)

Viene apagada, porque Windows solo entrega ese dato a drivers del sistema. Para activarla, ve a **Ajustes → Temperatura del CPU**. Windows pide permiso una sola vez.

| | |
| --- | --- |
| **Qué instala** | [PawnIO](https://pawnio.eu), un driver firmado y de código abierto, y un pequeño servicio que solo lee la temperatura |
| **Procesadores** | AMD Ryzen (probado) e Intel Core (todavía sin probar) |
| **Cómo quitarla** | Apaga la opción o desinstala Voltray |

> [!WARNING]
> Algunos anticheat pueden bloquear este driver. Hay reportes de que FACEIT lo hace. Si juegas competitivo, revisa sus reglas antes de activarla. Todo lo demás en Voltray funciona sin ella.

## Preguntas frecuentes

<details>
<summary><b>No aparece mi dispositivo</b></summary>

Enciéndelo, espera unos segundos y presiona actualizar arriba en el panel. Si es Bluetooth, comprueba que Windows muestre su batería en **Configuración → Bluetooth y dispositivos**. Los AirPods solo informan mientras están en uso o con el estuche abierto.
</details>

<details>
<summary><b>No puedo cambiar el brillo de mi monitor</b></summary>

El monitor necesita una opción llamada **DDC/CI**, que está en su propio menú y fuera del alcance de Windows. Haz clic en el ícono de información junto al monitor para ver los pasos. Las pantallas de notebooks no son compatibles.
</details>

<details>
<summary><b>Dice "Midiendo" en lugar del tiempo restante</b></summary>

Voltray aprende de tu propio uso. La estimación aparece cuando el nivel de batería cambió un par de veces.
</details>

<details>
<summary><b>Veo unos AirPods que no son míos</b></summary>

Los AirPods anuncian su batería sin decir de quién son, así que pueden aparecer unos que estén muy cerca de tu PC. Haz clic en ellos y elige **Ocultar**.
</details>

<details>
<summary><b>¿Envía mis datos a algún lado?</b></summary>

No. No hay cuentas, estadísticas ni publicidad. Voltray usa internet para tres cosas: preguntar a GitHub una vez por día cuál es la última versión, algo que puedes desactivar; un ping a `1.1.1.1` mientras la sección de red está en pantalla; y la descarga de PawnIO si activas la temperatura del CPU.
</details>

<details>
<summary><b>¿Cómo lo desinstalo?</b></summary>

En **Configuración de Windows → Aplicaciones → Aplicaciones instaladas → Voltray**. También se quita el servicio de temperatura, y el driver si lo instaló Voltray. Tus ajustes quedan en `%APPDATA%\voltray`; borra esa carpeta si no los quieres.
</details>

## Para desarrolladores

Voltray está escrito en Rust, sin motor web. [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) (en inglés) explica cómo compilarlo, agregar un dispositivo o un idioma, y publicar una versión. Los cambios están en el [historial](CHANGELOG.md).

[Licencia MIT](LICENSE). Los módulos de temperatura del CPU en `assets/pawnio` son de PawnIO, con licencia LGPL 2.1.

Voltray es un proyecto independiente, sin relación con las marcas mencionadas.
