# yaho.diantowa.com

The landing page: plain files in `public/`, served by a Cloudflare Worker with static assets only.

```sh
bunx wrangler dev        # http://localhost:8787
bunx wrangler deploy     # publishes to yaho.diantowa.com
```

Files with `-vN` in their name are cached for a year: change one, and give it the next number, in `index.html`, `404.html` and `_headers`.

`art/` holds yaho, one picture for each mood (felt, drawn once, so it stays the same creature): `asleep`, `look`, `yaho`, `puzzled`, `searching`, `wave`, 1640 and 820 pixels wide, and the mountains behind it.

The window on the page copies `crates/yaho-window` (its words, states, face and default colours). Change it there, and change it here too. The page never asks for the camera, and `_headers` forbids it.
