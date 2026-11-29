#include <atomic>
#include <array>
#include <cstdint>
#include <cstdlib>
#include <iostream>
#include <thread>
#include <vector>
#include <utility>
#include <limits>

// Native reference counterpart of the Rust admission protocol.
// Each bank is single-use. Owner must keep it alive until all leases retire.
template<std::size_t N> class Bank {
    static_assert(N > 0);
    static constexpr std::uint32_t sealed = std::uint32_t{1} << 31;
    static constexpr std::uint32_t max_writers = sealed - 1;
    static_assert(std::atomic<std::uint32_t>::is_always_lock_free);
    std::atomic<std::uint32_t> state{0};
    std::array<std::atomic<std::uint32_t>, N> counts{};
    void hit(std::size_t i) noexcept {
        auto n = counts[i].load(std::memory_order_relaxed);
        while (n != UINT32_MAX && !counts[i].compare_exchange_weak(n, n+1, std::memory_order_relaxed)) {}
    }
public:
    Bank() noexcept { for (auto& c : counts) c.store(0, std::memory_order_relaxed); }
    class Writer {
        friend Bank;
        Bank* bank;
        explicit Writer(Bank* b) noexcept : bank(b) {}
    public:
        Writer(const Writer&) = delete;
        Writer& operator=(const Writer&) = delete;
        Writer(Writer&& other) noexcept : bank(std::exchange(other.bank, nullptr)) {}
        ~Writer() { if (bank) bank->state.fetch_sub(1, std::memory_order_acq_rel); }
        explicit operator bool() const noexcept { return bank != nullptr; }
        template<std::size_t I> void hit() noexcept { static_assert(I<N); if (bank) bank->hit(I); }
    };
    Writer admit() noexcept {
        auto s = state.load(std::memory_order_relaxed);
        while ((s & sealed)==0 && s != max_writers) {
            if (state.compare_exchange_weak(s, s+1, std::memory_order_acq_rel)) return Writer(this);
        }
        return Writer(nullptr);
    }
    void seal() noexcept { state.fetch_or(sealed, std::memory_order_acq_rel); }
    enum class Snapshot { pending, complete, saturated };
    Snapshot snapshot(std::array<std::uint32_t,N>& out) const noexcept {
        if (state.load(std::memory_order_acquire) != sealed) return Snapshot::pending;
        bool ok=true;
        for (std::size_t i=0;i<N;++i) {
            out[i]=counts[i].load(std::memory_order_relaxed);
            ok=ok && out[i]!=UINT32_MAX;
        }
        return ok?Snapshot::complete:Snapshot::saturated;
    }
};
static void check(bool b) { if (!b) std::abort(); }
int main() {
    using B=Bank<2>;
    { B b; std::array<std::uint32_t,2> out{99,99};
      check(b.snapshot(out)==B::Snapshot::pending);
      { auto w=b.admit(); check(bool(w)); w.hit<0>(); b.seal(); b.seal();
        check(!b.admit()); check(b.snapshot(out)==B::Snapshot::pending);
        check(out[0]==99 && out[1]==99); w.hit<1>(); }
      check(b.snapshot(out)==B::Snapshot::complete); check(out[0]==1&&out[1]==1);
      check(!b.admit()); check(b.snapshot(out)==B::Snapshot::complete); }
    for (unsigned round=0;round<100;++round) {
        B b; std::atomic<unsigned> ready{0}, admitted{0}; std::atomic<bool> start{false}, release{false};
        std::vector<std::thread> threads;
        for (unsigned i=0;i<4;++i) threads.emplace_back([&]{
            ready.fetch_add(1); while(!start.load()) std::this_thread::yield();
            auto w=b.admit(); if(!w) return;
            admitted.fetch_add(1); for(unsigned j=0;j<100;++j) w.hit<0>();
            while(!release.load()) std::this_thread::yield();
            w.hit<1>();
        });
        while(ready.load()!=4) std::this_thread::yield();
        start.store(true);
        if (round%2==0) while(admitted.load()==0) std::this_thread::yield();
        b.seal(); check(!b.admit()); release.store(true);
        std::array<std::uint32_t,2> out{};
        while(b.snapshot(out)==B::Snapshot::pending) std::this_thread::yield();
        const auto before_join=out;
        for(auto& t:threads) t.join();
        check(before_join[0]==admitted.load()*100 && before_join[1]==admitted.load());
        check(b.snapshot(out)==B::Snapshot::complete && out==before_join);
    }
    std::cout<<"100 concurrent seal/admit races plus deterministic lifecycle passed\n";
}
