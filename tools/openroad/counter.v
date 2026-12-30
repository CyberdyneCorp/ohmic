// An 8-bit counter with reset, enable and a value to start from. The last output says that it wraps.
module counter (
    input  wire       clk,
    input  wire       rst_n,
    input  wire       en,
    input  wire       load,
    input  wire [7:0] data,
    output reg  [7:0] count,
    output wire       wrap
);
    assign wrap = en & (&count);

    always @(posedge clk or negedge rst_n)
        if (!rst_n) count <= 8'd0;
        else if (load) count <= data;
        else if (en) count <= count + 8'd1;
endmodule
