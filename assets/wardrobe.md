# Your own mascots and outfits

Put a `.txt` file in `mascots/` or `outfits/`, then choose **Settings…** in the
Claude Tracker menu again. It appears there.

## Mascot (`mascots/robot.txt`)

A grid up to 16 by 16. `B` is body, `E` is an eye, a dot is empty.

```
name = Robot

................
....BBBBBBBB....
....BEEBBEEB....
....BBBBBBBB....
..BBBBBBBBBBBB..
....BBBBBBBB....
....BBBBBBBB....
.....BB..BB.....
.....BB..BB.....
```

## Outfit (`outfits/bow-tie.txt`)

`top` is the row the first line is drawn on: 0 is the top of the grid, -2 is two
rows above it. Give a colour for every letter you use. Split frames with `---`
to animate.

```
name = Bow tie
top = 9
R = #C0392B

.....RR..RR.....
.....RRRRRR.....
.....RR..RR.....
```
