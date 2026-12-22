import { AtWork } from "./components/AtWork";
import { BenchBand } from "./components/BenchBand";
import { Cta } from "./components/Cta";
import { Features } from "./components/Features";
import { Showcase } from "./components/features/Showcase";
import { Footer } from "./components/Footer";
import { Hero } from "./components/Hero";
import { Nav } from "./components/Nav";
import { ProductShot } from "./components/ProductShot";
import { ScrollStatement } from "./components/ScrollStatement";

export function App() {
  return (
    <div className="rails">
      <Nav />
      <main>
        <Hero />
        <ProductShot />
        <ScrollStatement />
        <Showcase />
        <Features />
        <AtWork />
        <BenchBand />
        <Cta />
      </main>
      <Footer />
    </div>
  );
}
