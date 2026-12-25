// Standalone producer fixture for native-v1.test.mjs
#include <fastllm_runtime/hub/fastllm_hub_v1.h>
#include <cassert>
#include <cstdio>
#include <string>
#include <thread>

int main() {
    fhv1::Profile profile{"example", "测试\n\"model\\", 4096, 1, true, false, true, false, "mtp", true};
    fhv1::Meter meter;
    fhv1::Json out;
    auto dump = [](fhv1::View v) { assert(!v.empty()); std::printf("%.*s\n", int(v.size()), v.data()); };
    dump(out.render(profile, meter, true));
    dump(out.render(profile, meter, false));
    {
        fhv1::Run request(meter, 1);
        assert(request.pending);
        fhv1::Run busy(meter, 1);
        assert(!busy.pending);
        dump(out.render(profile, meter, false));
    }
    {
        fhv1::Run request(meter, 1);
        request.timing.token();
        request.finish(20, 12, 1);
    }
    fhv1::Sample sample;
    sample.active = 0;
    sample.proposed = 9;
    sample.accepted = 5;
    dump(out.render(profile, meter, false, sample));
    auto run = [&] {
        for (int i = 0; i < 1000; ++i) {
            fhv1::Run request(meter, 2);
            assert(request.pending);
            request.timing.token();
            request.finish(20, 12, 1);
        }
    };
    std::thread worker(run);
    run();
    worker.join();
    auto total = meter.read();
    assert(total.active == 0 && total.ok == 2001 && total.failed == 1 && total.rejected == 1);
    std::string oversized(8192, 'x');
    profile.model = oversized;
    assert(out.render(profile, meter, false).empty());
}
