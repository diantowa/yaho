# yaho.diantowa.com

The landing page: plain files in `public/`, served by a Cloudflare Worker. `worker.js` runs for the film alone: Safari plays a video only from a server that answers byte ranges, which static assets don't.

```sh
bunx wrangler dev        # http://localhost:8787
bunx wrangler deploy     # publishes to yaho.diantowa.com
```

Files with `-vN` in their name are cached for a year: change one, and give it the next number, in `index.html`, `404.html` and `_headers`.

`art/` holds yaho, one picture for each mood (felt, drawn once, so it stays the same creature): `asleep`, `look`, `yaho`, `puzzled`, `searching`, `wave`, 1640 and 820 pixels wide, and the mountains behind it.

`site-v4.css` starts with the design system: colours, type roles, spaces, corners and control sizes, then the parts sections share (`.split`, `.head`, `.card`, `.btn`, `.rows`). A new section is made of those; add a token before writing a size of its own.

"How it goes" is a 30 second film without sound (`public/art/how-v2.mp4`, its still `how-v2.webp`). Its source is a HyperFrames project in `video/`: `npm run assets` once, `npm run check`, `npm run render`, then encode `renders/how.mp4` to 1200x900 into `public/art/` under the next number. The film keeps its bottom right corner empty for the pause button. When a step starts at another second, change that step's `data-at` in `index.html`. With reduced motion the film waits to be played. Its first step shows the one-line install. Its second goes through the poses fast and without a count, because a clear face takes seconds: neither the film nor the words beside it should make that sound like work.

The window on the page and in the film copies `crates/yaho-window`, in the page's own type and colours: the same words and states, the `simple` face on the page (yaho already stands beside it) and the `felt` one in the film. Change it there, and change it in both.

The hero's first button is Download, and it leads to "Invite it in". When a package is out and a real login worked with it, its row there gets a button to the file instead of "Next" or "Coming", and the line under the hero's buttons names the system. The page never asks for the camera, and `_headers` forbids it.
