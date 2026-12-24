// Draws in the window, like a game. Only the name of this file comes from RPG Maker MV: the
// test recognises the engine by it.
var context = document.querySelector('canvas').getContext('webgl');
function draw() {
  if (context) {
    context.clearColor(Math.random(), 0, 0, 1);
    context.clear(context.COLOR_BUFFER_BIT);
  }
  requestAnimationFrame(draw);
}
draw();
