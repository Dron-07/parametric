# Limpieza de myai

- Retiré exportaciones internas y la regla huérfana de `model-menu__trigger`. La regla global cubre el movimiento reducido.
- Unifiqué el formato `es-ES`, incluido el separador decimal de `tok/s`, el cálculo de días y el criterio de delegadas en curso.
- Compartí bordes, fondos y estilos de tooltips en `ui.css`. Los tokens conservan los tamaños y el orden de apilamiento previos.
- Contrasté los 19 comandos Tauri y los cuatro eventos con los tipos de Rust, sus argumentos y sus consumidores. Ajusté la nulabilidad y la presencia de los campos de chat, estadísticas y delegadas en TypeScript y en la simulación.
- Reutilicé la lectura de opciones de lanzador, valores entre comillas de plantillas y cadenas GGUF. Las pruebas existentes siguen en el repositorio.
- Conservé el esfuerzo «Razonar», las respuestas con razonamiento y la compatibilidad con `thinking` en `/api/delegate` y la migración de chats.
- Conservé los dos recorridos GGUF. La detección de adaptadores inspecciona las primeras 64 entradas, mientras que la lectura de metadatos recorre la cabecera completa.
- Verificación estática con Git y lectura de código. La compilación y las pruebas quedan para el orquestador.
