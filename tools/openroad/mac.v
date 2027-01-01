// Multiplies two numbers of 16 bits and adds the product to a sum of 40 bits, in three steps of the clock.
module mac (
    input  wire        clk,
    input  wire        rst_n,
    input  wire        clear,
    input  wire        valid,
    input  wire [15:0] a,
    input  wire [15:0] b,
    output reg  [39:0] sum,
    output reg         ready
);
    reg [15:0] left, right;
    reg [31:0] product;
    reg        first, second;

    always @(posedge clk or negedge rst_n)
        if (!rst_n) begin
            left    <= 16'd0;
            right   <= 16'd0;
            product <= 32'd0;
            sum     <= 40'd0;
            first   <= 1'b0;
            second  <= 1'b0;
            ready   <= 1'b0;
        end else begin
            left    <= a;
            right   <= b;
            product <= left * right;
            first   <= valid;
            second  <= first;
            ready   <= second;
            if (clear) sum <= 40'd0;
            else if (second) sum <= sum + {8'd0, product};
        end
endmodule
