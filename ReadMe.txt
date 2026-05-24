Simple video cutting tool

-- Assumes you already use:
* ffmpeg
* ffplay
and have these installed correctly to be accessed via commandline

uses crates:
ffmpeg-next 8.1.0
image 0.25.9
rand 0.10.1
sdl2 0.38 with feature: image

some of these require manual installation or setting up

Usage: vamphetamine -i mymovie.mp4
on first run: creates a mymovie.vdata dump of frames for fast indexing using SDL2 to view thumbs
on subsequent run: loads directly into the SDL2 for fast index.

USAGE of binary:

use: (left  mouse) to select first frame
use: (right mouse) to select last  frame
use: (escape) to undo selection

WASD
a: move left
d: move right

hit: return to preview selection (ffplay)
hit c to cut video (ffmpeg)
hit r to randomize position within thumbnail preview

the cut video files are saved with a random number in the same folder as the binary.  
