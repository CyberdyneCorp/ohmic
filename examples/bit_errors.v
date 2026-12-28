// A sender of random bits and a receiver that samples them behind a cable and counts the wrong ones.
`timescale 1ns / 10ps

module link_test #(parameter bits = 200, parameter real period = 10.0) (output line, input back);
    reg bit = 0;
    integer seed = 7, sent = 0;

    // The pin follows 0.4 ns after the bit, and falls a little later than it rises.
    driver out(line, bit);

    receiver in(back);
    defparam in.delay = 0.9 * period;

    initial $timeformat(-9, 1, " ns", 0);

    initial fork
        begin : send
            repeat (bits) begin
                bit = $random(seed);
                sent = sent + 1;
                -> in.start;
                #period;
            end
            disable watch;
            $display("%0d bits, %0d wrong", sent, in.wrong);
            $finish;
        end
        begin : watch
            forever @(in.wrong) if (in.wrong == 1) $display("first wrong bit at %0t", $time);
        end
    join
endmodule

module driver(output pin, input bit);
    buf (pin, bit);
    specify
        (bit => pin) = (0.4, 0.6);
    endspecify
endmodule

module receiver(input pin);
    parameter real delay = 5.0;
    integer wrong = 0;
    event start;

    always @(start) begin
        #delay;
        if (pin !== link_test.bit) wrong = wrong + 1;
    end
endmodule
