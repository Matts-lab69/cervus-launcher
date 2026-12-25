# Optimización y juegos protegidos

Revisión de fuentes: 25 de diciembre de 2026. La compatibilidad técnica con un motor no implica autorización del editor ni certificación de su anticheat.

## Matriz de decisión

| Función | Fortnite / juegos protegidos | Juego sin protección cuya política permite mods | Compatibilidad desconocida |
|---|---|---|---|
| Ajustes gráficos del menú oficial | Recomendable | Recomendable | Usar solo opciones documentadas |
| Configuración gráfica del SO o del controlador, según documentación oficial | Recomendable | Recomendable | Verificar documentación del fabricante |
| Edición directa de INI por Cervus | No automatizar | Requiere autorización del editor y backend transaccional validado | No automatizar |
| OptiBep / BepInEx | No utilizar | Solo en títulos cuyo editor permite expresamente el mod y con un backend seguro | No utilizar |
| Modificación de anticheat, binarios o memoria | No | No como función de optimización de Cervus | No |

BepInEx es un framework de plugins para Unity y puede modificar métodos durante la ejecución. No equivale a reducir la calidad gráfica desde el menú. Fortnite utiliza Unreal, por lo que OptiBep tampoco es el optimizador apropiado para su motor. No hay prueba ni certificación de Epic para Cervus. La ausencia de un marcador de anticheat nunca autoriza una modificación de archivos.

## Fortnite: perfil recomendado sin tocar archivos del juego

1. Abrir Fortnite desde su iniciador oficial, entrar en Ajustes > Vídeo y seleccionar el **modo Rendimiento** si está disponible; aplicar y reiniciar el juego.
2. Elegir calidad gráfica baja. Ajustar resolución y escala de renderizado desde el menú hasta conseguir una imagen legible y FPS estables. En una iGPU Radeon Vega 8, comenzar por calidad baja, medir y aumentar calidad gradualmente; no se garantiza una cifra de FPS.
3. Elegir un límite de FPS realista y estable desde el menú del juego. Reducirlo si aparecen caídas frecuentes, temperaturas excesivas o saltos de tiempo entre fotogramas.
4. Desmarcar las texturas de alta resolución desde la biblioteca del Epic Games Launcher si no se necesitan. Esta es una opción oficial.
5. Mantener los controladores gráficos actualizados. En Windows, revisar Modo de juego, modo de energía y preferencia de GPU desde Configuración, según las instrucciones de Epic. En portátiles con una única iGPU, la preferencia de GPU no crea una GPU más rápida.
6. En CachyOS, seguir la guía oficial de Epic para la beta de Fortnite con Proton y EAC Linux v2. No cambiar Secure Boot, componentes de seguridad, firmas, servicios ni archivos de anticheat para intentar obtener compatibilidad. La beta tiene limitaciones, incluidas las competiciones que requieren condiciones de integridad adicionales.

## Cómo comprobar rendimiento sin alterar el juego

Usar el indicador de FPS que proporciona el propio juego. Comparar sesiones similares con la misma resolución, modo gráfico y temperatura, cambiando un solo ajuste a la vez; registrar FPS medido, estabilidad y calidad visual. No utilizar macros, herramientas de modificación visual o shaders externos, ni plugins que inspeccionen/modifiquen el proceso. Si BattlEye rechaza una aplicación, cerrar esa aplicación y usar la asistencia oficial; no intentar ocultarla.

## Fuentes oficiales

- [Epic: software de terceros y riesgo de sanciones](https://www.epicgames.com/help/c-34254770/c-40491939/a15028164?lang=en-US).
- [Epic: activar el modo Rendimiento en Fortnite](https://www.epicgames.com/help/c-34254770/c-38015632/a20197720).
- [Epic: mejorar FPS en Windows](https://www.epicgames.com/help/c-34254770/c-38015632/improve-low-fps-in-fortnite-on-pc-a25544495).
- [Epic: problemas gráficos en Fortnite](https://www.epicgames.com/help/c-34254770/c-38015632/a14140539?lang=en-US).
- [Epic: programas no permitidos por BattlEye](https://www.epicgames.com/help/c-36624475/c-40714782/ausschluss-wegen-unzulassigem-programm-battleye-a20061018).
- [Epic: Fortnite en Linux](https://www.epicgames.com/help/c-34254770/c-33726977/can-i-play-fortnite-on-linux-a22610900).
- [Epic Online Services: Fortnite en Linux en beta](https://onlineservices.epicgames.com/news/eac-linux-v2-brings-fortnite-to-linux-in-beta).
- [BepInEx: documentación del framework](https://docs.bepinex.dev/).
