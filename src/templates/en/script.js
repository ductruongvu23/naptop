// Naptop runs update() before every picture. Save this file and the wallpaper loads it again.
//
// You can use:
//   layer("name")  a layer of the wallpaper. Read and change everything it has: x, y, size, color, opacity...
//   audio          bass, mid, treble, volume from 0 to 1, and bands with 64 steps from low to high
//   mouse          x, y from -1 to 1 (0 is the middle of the screen), down while the left button is held
//   time           hour, minute, second, day, month, year, weekday (0 is Sunday),
//                  passed is how many seconds the wallpaper has run
//   song           title, artist, album, state is "playing", "paused" or "stopped"
//
// An example for a layer with the name "Clock", to write between the two brackets below:
//   const clock = layer("Clock");
//   clock.size = 18 + audio.bass * 4;
//   if (time.hour >= 18) clock.color = "#FFC48A";

export function update() {
}
