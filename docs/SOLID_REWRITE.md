# Solid UI Rewrite 

We need to redo the UI. There's no reason the launcher should take 5 seconds to open on a decent computer. The current React implementation is a complete rat's nest.
Literally just go to `src/App.tsx` to see the worst code you've ever seen in your life - like a hundred separately instantiated floating state variables and several `useEffect` hooks that run on every re-render make state dependencies transient and seriously hurt performance, code reasoning, debugging, etc. React is slow, which is killing gains we could be getting from using Tauri instead of Electron.

> NOTE:
> Brawl Online currently uses React on Electron. React is very slow. However, they are using a state management library called `zustand` which allows them to incorporate slightly more fine-grained reactive rendering, though it's still not as good as what Solid natively provides.

On top of this, the UI doesn't use any professional component libraries that a real product would, and as a result it looks completely slop-coded.
Elements are badly aligned, form controls aren't consistently styled, and it looks like a middle-schooler's pet project instead of a professional product.
We need to improve UI reasoning, performance (huge) and look n' feel. I am proposing a rewrite of the UI entirely.

That rewrite involves a few key components:

## React -> Solid 

The underlying reactivity library driving the state updates. This is especially warranted because of a few reasons.

1. Solid already uses TSX and the component/UI authoring workflow will be very similar and familiar to devs.
2. Solid ships a much smaller JS bundle when built, reducing load times, and initial startup time in theory.
3. Solid uses a fine-grained reactivity model which reduces state updates to ONLY updating specific elements that provably need them. In contrast, React re-renders the entire page when one element changes, which seriously nukes performance.


## DIY slop UI components -> solid-ui

[solid-ui](https://www.solid-ui.com/) is a port of the extremely popular professional standard, [shadcn/ui](https://ui.shadcn.com/).
It is necessary to use a professional component library because it enables us to forego so many stupid minutiae we should have the luxury of never thinking about.
These component libraries are also SOURCE-FIRST meaning the approach is to literally copy the components into our repo and edit the source code if necessary, which reduces vendor lock-in and dependency bolting. One example of terrible slop UI is the control configuration menu in the settings panel - everything is disproporationately aligned and it looks awful. We need to seriously revamp this.

## Philosophy

We are currently locked into a webview-based architecture. However, this isn't inherently bad. With Tauri, which is the fastest way to ship a webview, and Solid, which is the fastest client-side JavaScript framework, we can achieve exceptional performance. It won't be as good as a native GPUI implementation in Rust or something to that effect, but we do have on advantage over that - professional UI capability from a rich ecosystem and tooling PoV. Native UI components are never styled in as sophisticated detail and usually can't be. I think rewriting to Solid and incorporating a component library is the best way to hugely up our professional presentation and look a lot more put-together than Brawl Online which is currently using a rough fork of the Slippi launcher. We should lean into the webview architecture and pull this off. The performance will be great, the look n' feel will be exceptional, and it will feel much less like a vibe-coded slop-fest.
